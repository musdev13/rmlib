package rml.ingame;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.List;
import java.util.Locale;

/** The files section: a folder as tiles or a list, a preview, and the changes that can be taken back. */
final class FilesView {
    private static final int BAD = 0xFF6B6B, PLAIN = 0xA8A8A8, WARN = 0xF0C060, GOOD = 0x9CE07A;
    private static final int NONE = 0, RENAME = 1, COPY = 2, FOLDER = 3, DELETE = 4;
    private static final int PREVIEW_CHARS = 24000, IMAGE_BYTES = 4 << 20, IMAGE_SIDE = 2048;

    private static final class Preview {
        String kind;
        List<String> lines;
        Png picture;
        Art.Sprite sprite;
        int language, width, height;
    }

    private final Ui ui;
    private final ConfigView config;
    private final Work work = new Work();
    private final RemoteView sftp;
    /** Whether the server side is shown in place of the local files. */
    private boolean remote;
    private Path game, dir;
    private final Deque<Path> back = new ArrayDeque<>(), forward = new ArrayDeque<>();
    private Disk.Listing listing;
    private String failure, select;
    private int generation, previewGeneration;
    private int chosen = -1, scroll, previewScroll, sort;
    private boolean reversed, tiles = true, busy;
    private final Editor path = new Editor(false), filter = new Editor(false), field = new Editor(false);
    private String filtered = "";
    private int asking = NONE;
    private Path subject;
    private Preview preview;
    private List<String> wrapped;
    private int wrappedWidth;
    private final Deque<Disk.Step> undo = new ArrayDeque<>();
    private String message;
    private int messageColor;
    private long messageUntil;
    private boolean offerUndo;
    private int clickedIndex = -1;
    private long clickedAt;
    private double paneRight;
    private int columns = 1;

    FilesView(Ui ui, ConfigView config) {
        this.ui = ui;
        this.config = config;
        sftp = new RemoteView(ui, config, () -> {
            remote = false;
            ui.focus = null;
            list();
        });
    }

    private static String tr(String en, String ru) { return RecipesView.tr(en, ru); }

    private void say(int color, String text, boolean canUndo) {
        message = text;
        messageColor = color;
        offerUndo = canUndo;
        messageUntil = System.currentTimeMillis() + 6000;
        Hooks.debug("files says: " + text);
    }

    void open() {
        if (game == null) {
            game = Disk.gameDir(System.getProperty("sun.java.command"), System.getProperty("user.dir", "."));
            dir = game;
            showPath();
        }
        asking = NONE;
        if (remote) sftp.open(game, dir);
        else list();
    }

    private void showPath() {
        path.set(dir.toString());
        path.selectAll();
    }

    private Disk.Entry entry() { return listing == null || chosen < 0 || chosen >= listing.entries.size() ? null : listing.entries.get(chosen); }

    private Path chosenPath() {
        Disk.Entry e = entry();
        return e == null ? null : dir.resolve(e.name);
    }

    /** Reads the folder again; the choice stays on the same name. */
    private void list() {
        final Path at = dir;
        final String want = filtered;
        final int mine = ++generation;
        if (select == null && entry() != null) select = entry().name;
        work.read(() -> Disk.list(at, want, Disk.CAP), (l, e) -> {
            if (mine != generation) return;
            failure = e == null ? null : Work.why(e);
            listing = l;
            chosen = -1;
            if (l != null) {
                Disk.sort(l.entries, sort, reversed);
                for (int i = 0; i < l.entries.size(); i++) if (l.entries.get(i).name.equals(select)) chosen = i;
            }
            select = null;
            look();
            Hooks.debug("files " + at + (l == null ? " " + failure : " " + l.entries.size() + (l.capped ? " capped" : "")));
        });
    }

    private void go(Path to, boolean remember) {
        if (remember && !to.equals(dir)) {
            back.push(dir);
            forward.clear();
        }
        dir = to;
        listing = null;
        chosen = -1;
        scroll = 0;
        filtered = "";
        filter.set("");
        asking = NONE;
        ui.focus = null;
        showPath();
        list();
        look();
    }

    private void up() {
        Path p = dir.getParent();
        if (p == null) return;
        select = dir.getFileName().toString();
        go(p, true);
    }

    private void historyBack() {
        if (back.isEmpty()) return;
        forward.push(dir);
        go(back.pop(), false);
    }

    private void historyForward() {
        if (forward.isEmpty()) return;
        back.push(dir);
        go(forward.pop(), false);
    }

    /** Enter in the path bar: to a folder, or to the folder of a file with the file chosen. */
    private void typedPath() {
        try {
            final Path to = Disk.resolve(dir, System.getProperty("user.home"), path.text());
            work.read(() -> Files.isDirectory(to) ? 1 : Files.exists(to) ? 2 : 0, (kind, e) -> {
                if (e != null || kind == 0) say(BAD, tr("There is no such folder", "Такой папки нет"), false);
                else if (kind == 1) go(to, true);
                else {
                    select = to.getFileName().toString();
                    go(to.getParent(), true);
                }
            });
        } catch (Disk.Refused e) {
            say(BAD, Work.why(e), false);
        }
    }

    private static String extension(String name) {
        int i = name.lastIndexOf('.');
        return i < 0 ? "" : name.substring(i + 1).toLowerCase(Locale.ROOT);
    }

    /** Reads what the preview shows. */
    private void look() {
        final Disk.Entry e = entry();
        final int mine = ++previewGeneration;
        preview = null;
        wrapped = null;
        previewScroll = 0;
        if (e == null || e.dir || !e.file) return;
        final Path p = dir.resolve(e.name);
        work.read(() -> read(p, e), (v, x) -> {
            if (mine != previewGeneration) return;
            if (x != null) {
                Hooks.debug("files preview: " + x);
                return;
            }
            preview = v;
        });
    }

    private static Preview read(Path p, Disk.Entry e) throws IOException {
        Preview v = new Preview();
        if (extension(e.name).equals("png")) {
            v.kind = "PNG";
            if (e.size > IMAGE_BYTES) return v;
            byte[] b = Disk.head(p, IMAGE_BYTES);
            // The size is in the first chunk; a huge picture must not be decoded inside the game.
            if (b.length < 24 || number(b, 16) > IMAGE_SIDE || number(b, 20) > IMAGE_SIDE || number(b, 16) < 1 || number(b, 20) < 1) return v;
            Png full = Png.read(new ByteArrayInputStream(b));
            v.width = full.w;
            v.height = full.h;
            // An animated texture keeps its frames below each other.
            int h = full.h > full.w && full.h % full.w == 0 ? full.w : full.h;
            double k = Math.min(1, 64.0 / Math.max(full.w, h));
            Png small = new Png(Math.max(1, (int) (full.w * k)), Math.max(1, (int) (h * k)));
            for (int y = 0; y < small.h; y++) for (int x = 0; x < small.w; x++) small.px[y * small.w + x] = full.px[(int) (y / k) * full.w + (int) (x / k)];
            v.picture = small;
            return v;
        }
        TextFile f = TextFile.load(p);
        if (f.binary) return v;
        v.language = Syntax.of(e.name);
        v.lines = new ArrayList<>();
        String t = f.text.length() > PREVIEW_CHARS ? f.text.substring(0, PREVIEW_CHARS) : f.text;
        for (String line : t.split("\n", -1)) v.lines.add(line.replace("\t", "    ").replace("\r", ""));
        return v;
    }

    private static int number(byte[] b, int at) { return (b[at] & 255) << 24 | (b[at + 1] & 255) << 16 | (b[at + 2] & 255) << 8 | b[at + 3] & 255; }

    // Actions

    private void openEntry() {
        Disk.Entry e = entry();
        if (e == null) return;
        if (e.dir) go(dir.resolve(e.name), true);
        else if (editable()) edit();
    }

    private boolean editable() {
        Disk.Entry e = entry();
        return e != null && e.file && !extension(e.name).equals("png") && (preview == null || preview.lines != null);
    }

    private void edit() {
        config.open(chosenPath());
        ui.select(Ui.CONFIG);
    }

    private void ask(int what) {
        if (busy) return;
        Disk.Entry e = entry();
        if (what != FOLDER && e == null) return;
        asking = what;
        subject = what == FOLDER ? dir : chosenPath();
        ui.focus = what == DELETE ? null : field;
        String name = e == null ? "" : e.name;
        if (what == RENAME) field.set(name);
        else if (what == COPY) {
            int dot = e.dir ? -1 : name.lastIndexOf('.');
            field.set(dot <= 0 ? name + " (2)" : name.substring(0, dot) + " (2)" + name.substring(dot));
        } else field.set("");
        field.selectAll();
    }

    private void answer() {
        final int what = asking;
        final Path at = subject, to;
        final String typed = field.text(), folder = dir.toString();
        asking = NONE;
        ui.focus = null;
        try {
            // A copy may go anywhere: a name, a relative or a full path.
            to = what == COPY ? Disk.resolve(dir, System.getProperty("user.home"), typed) : null;
        } catch (Disk.Refused e) {
            say(BAD, Work.why(e), false);
            return;
        }
        if (what == RENAME && typed.equals(at.getFileName().toString())) return;
        busy = true;
        final Path home = game;
        work.write(() -> what == RENAME ? Disk.rename(at, typed) : what == COPY ? Disk.copy(at, to) : what == FOLDER ? Disk.folder(at, typed) : Disk.trash(home, at), (step, e) -> {
            busy = false;
            if (e != null) {
                say(BAD, Work.why(e), false);
                list();
                return;
            }
            undo.push(step);
            while (undo.size() > 100) undo.removeLast();
            String name = at.getFileName() == null ? "" : at.getFileName().toString();
            if (what == RENAME) config.renamed(at, step.now);
            if (what != DELETE && step.now.getParent().toString().equals(folder)) select = step.now.getFileName().toString();
            say(GOOD, what == RENAME ? tr("Renamed to ", "Переименовано в ") + typed
                    : what == COPY ? tr("Copied to ", "Скопировано в ") + step.now.getFileName()
                    : what == FOLDER ? tr("Folder created: ", "Создана папка ") + typed
                    : tr("Moved to " + Disk.TRASH + ": ", "Убрано в " + Disk.TRASH + ": ") + name, true);
            list();
        });
    }

    private void undoLast() {
        if (busy || undo.isEmpty()) return;
        final Disk.Step s = undo.peek();
        final Path home = game;
        busy = true;
        work.write(() -> {
            Disk.undo(home, s);
            return true;
        }, (ok, e) -> {
            busy = false;
            if (e != null) say(BAD, Work.why(e), false);
            else {
                undo.remove(s);
                if (s.before != null) {
                    config.renamed(s.now, s.before);
                    if (s.before.getParent().equals(dir)) select = s.before.getFileName().toString();
                }
                say(GOOD, tr("Undone", "Отменено"), false);
            }
            list();
        });
    }

    private void copyPath() {
        Path p = entry() == null ? dir : chosenPath();
        Input.current.copy(p.toString());
        say(GOOD, tr("Path copied", "Путь скопирован"), false);
    }

    /** The system's file manager, on the folder: opening a file itself could run it. */
    private void openInSystem() {
        final Path folder = entry() != null && entry().dir ? chosenPath() : dir;
        work.read(() -> {
            String os = System.getProperty("os.name", "").toLowerCase(Locale.ROOT);
            ProcessBuilder p = new ProcessBuilder(os.startsWith("windows") ? "explorer" : os.startsWith("mac") ? "open" : "xdg-open", folder.toString());
            File nothing = new File(os.startsWith("windows") ? "NUL" : "/dev/null");
            p.redirectOutput(nothing);
            p.redirectError(nothing);
            p.start();
            return true;
        }, (ok, e) -> say(e == null ? GOOD : BAD, e == null ? tr("Asked the system to open the folder", "Попросил систему открыть папку")
                : tr("The system's file manager could not be started", "Не удалось запустить файловый менеджер"), false));
    }

    // Input

    void type(int cp) {
        if (remote) {
            sftp.type(cp);
            return;
        }
        if (asking != NONE && asking != DELETE) field.type(cp);
        else if (ui.focus == path) path.type(cp);
        else if (ui.focus == filter && filter.type(cp)) refilter();
    }

    private void refilter() {
        filtered = filter.text();
        scroll = 0;
        list();
    }

    /** @return false if there was nothing to leave and the menu may close */
    boolean escape() {
        if (remote) return sftp.escape();
        if (asking != NONE) asking = NONE;
        else if (ui.focus == path) showPath();
        else if (!filtered.isEmpty()) {
            filter.set("");
            refilter();
        } else if (ui.focus != filter) return false;
        ui.focus = null;
        return true;
    }

    void key(int k, boolean ctrl, boolean shift) {
        if (remote) {
            sftp.key(k, ctrl, shift);
            return;
        }
        if (asking != NONE) {
            if (k == Keys.ENTER) answer();
            else if (asking != DELETE) field.key(k, ctrl, shift, Input.current, false);
            return;
        }
        if (ui.focus == path) {
            if (k == Keys.ENTER) {
                ui.focus = null;
                typedPath();
            } else path.key(k, ctrl, shift, Input.current, false);
            return;
        }
        if (ui.focus == filter) {
            if (k == Keys.ENTER) ui.focus = null;
            else if (filter.key(k, ctrl, shift, Input.current, false)) refilter();
            return;
        }
        if (ctrl && k == Keys.Z) undoLast();
        else if (ctrl && k == Keys.F) search();
        else if (ctrl && k == Keys.C) copyPath();
        else if (ui.alt && k == Keys.LEFT) historyBack();
        else if (ui.alt && k == Keys.RIGHT) historyForward();
        else if (k == Keys.BACKSPACE) up();
        else if (k == Keys.ENTER) openEntry();
        else if (k == Keys.F2) ask(RENAME);
        else if (k == Keys.DELETE) ask(DELETE);
        else if (listing != null && !listing.entries.isEmpty()) {
            int across = tiles ? columns : 1, by = k == Keys.LEFT ? -1 : k == Keys.RIGHT ? 1 : k == Keys.UP ? -across : k == Keys.DOWN ? across : 0;
            if (by == 0) return;
            chosen = chosen < 0 ? 0 : Math.max(0, Math.min(listing.entries.size() - 1, chosen + by));
            reveal = true;
            look();
        }
    }

    private boolean reveal;

    private void search() {
        ui.focus = filter;
        filter.selectAll();
    }

    void wheel(int notches, double x) {
        if (remote) {
            sftp.wheel(notches);
            return;
        }
        if (x >= paneRight) previewScroll -= notches * 3;
        else scroll -= notches * (tiles ? 1 : 3);
    }

    private void click(int i) {
        long now = System.currentTimeMillis();
        boolean twice = i == clickedIndex && now - clickedAt < 500 && i == chosen;
        clickedIndex = i;
        clickedAt = now;
        ui.focus = null;
        asking = NONE;
        if (twice) {
            clickedIndex = -1;
            openEntry();
        } else if (chosen != i) {
            chosen = i;
            look();
        }
    }

    // Drawing

    private static int tint(Disk.Entry e) {
        if (e.dir) return 0xD9A650;
        switch (extension(e.name)) {
            case "yml": case "yaml": case "properties": case "toml": case "cfg": case "conf": return 0x8FC7FF;
            case "json": case "mcmeta": case "bbmodel": return 0xF0B866;
            case "txt": case "md": case "log": return 0xE0E0E0;
            case "jar": case "zip": case "gz": return 0xC98AE0;
            case "png": case "jpg": return 0x7FD07F;
            case "dat": case "mca": case "mcr": case "nbt": return 0x6FC0B0;
            default: return 0x9A9A9A;
        }
    }

    /** A folder or a page in the colour of its kind, {@code u} points per pixel of 16. */
    static void icon(Ui g, Disk.Entry e, double x, double y, double u) {
        int c = tint(e), dark = c >> 1 & 0x7F7F7F;
        if (e.dir) {
            g.rect(x + u, y + 2 * u, 6 * u, 2 * u, dark);
            g.rect(x + u, y + 4 * u, 14 * u, 10 * u, dark);
            g.rect(x + 2 * u, y + 5 * u, 12 * u, 8 * u, c);
        } else {
            g.rect(x + 3 * u, y + u, 10 * u, 14 * u, dark);
            g.rect(x + 4 * u, y + 2 * u, 8 * u, 12 * u, c);
            for (int i = 0; i < 4; i++) g.rect(x + 5 * u, y + (4 + 2.5 * i) * u, (i == 3 ? 4 : 6) * u, u, dark);
        }
        if (e.link) {
            g.rect(x, y + 11 * u, 6 * u, 5 * u, 0);
            g.rect(x + u, y + 12 * u, 4 * u, 3 * u, 0xFFFFFF);
        }
    }

    private static String about(Disk.Entry e) {
        String kind = e.dir ? tr("Folder", "Папка") : !e.file ? tr("Not an ordinary file", "Не обычный файл") : Disk.size(e.size);
        return e.link ? kind + tr(", link", ", ссылка") : kind;
    }

    private static String[][] tip(Disk.Entry e) { return new String[][] {{e.name, "FFFFFF"}, {about(e), "AAAAAA"}, {Disk.date(e.time), "555555"}}; }

    private void button(Ui g, String t, double x, double y, double w, Runnable click) {
        g.rect(x, y, w, 13, 0);
        g.rect(x + 1, y + 1, w - 2, 11, click == null ? 0x3A3A3A : g.over(x, y, w, 13) ? 0x7F88BF : 0x6F6F6F);
        g.text(t, x + (w - g.wide(t, g.small)) / 2, y + 6.5 - 3.5 * g.small / g.scale, click == null ? 0x777777 : 0xFFFFFF, g.small);
        g.zone(x, y, w, 13, click);
    }

    void draw(Ui g, int x, int y, int w, int h) {
        work.pump();
        if (remote) {
            sftp.draw(g, x, y, w, h);
            return;
        }
        if (preview != null && preview.picture != null && preview.sprite == null) preview.sprite = g.art.cell(Art.PREVIEW, preview.picture);
        double textY = 6.5 - 3.5 * g.small / g.scale;
        button(g, "..", x, y, 16, dir.getParent() == null ? null : this::up);
        path.draw(g, x + 18, y, w - 18, 13, null, g.focus == path, false);
        filter.draw(g, x, y + 15, 120, 13, tr("Filter by name", "Фильтр по имени"), g.focus == filter, false);
        button(g, tiles ? tr("List", "Список") : tr("Tiles", "Плитки"), x + 122, y + 15, 40, () -> {
            tiles = !tiles;
            scroll = 0;
            reveal = true;
        });
        button(g, "SFTP", x + 164, y + 15, 32, () -> {
            remote = true;
            asking = NONE;
            ui.focus = null;
            sftp.open(game, dir);
        });
        if (listing != null) {
            int n = listing.entries.size();
            String t = listing.capped ? tr("first " + n + " shown, there are more: use the filter", "показаны первые " + n + ", есть ещё: сузьте фильтром") : n + tr(" items", " шт.");
            t = RecipesView.fit(g, t, w - 202);
            g.text(t, x + w - 2 - g.wide(t, g.small), y + 15 + textY, listing.capped ? WARN : 0x8C8C8C, g.small);
        }
        int top = y + 30, ph = h - 30 - 11, lw = w - Math.min(140, w / 3) - 2;
        paneRight = x + lw;
        RecipesView.pane(g, x, top, lw, ph);
        if (listing == null) ItemView.centre(g, failure != null ? failure : tr("Reading...", "Читаю..."), x, top, lw, ph);
        else if (listing.entries.isEmpty()) ItemView.centre(g, filtered.isEmpty() ? tr("Empty folder", "Пустая папка") : tr("Nothing matches", "Ничего не найдено"), x, top, lw, ph);
        else if (tiles) tiles(g, x, top, lw, ph);
        else list(g, x, top, lw, ph);
        preview(g, x + lw + 2, top, w - lw - 2, ph);

        if (message != null && System.currentTimeMillis() < messageUntil) {
            String t = RecipesView.fit(g, message, w - 60);
            g.text(t, x + 2, y + h - 8, messageColor, g.small);
            if (offerUndo && !undo.isEmpty()) {
                String u = tr("Undo", "Отменить");
                double ux = x + 8 + g.wide(t, g.small), uw = g.wide(u, g.small);
                g.text(u, ux, y + h - 8, 0x8FC7FF, g.small);
                g.rect(ux, y + h - 2, uw, 0.7, 0x8FC7FF);
                g.zone(ux - 2, y + h - 10, uw + 4, 10, this::undoLast);
            }
        } else {
            g.text(RecipesView.fit(g, busy ? tr("Working...", "Работаю...") : entry() != null ? entry().name + "  " + about(entry()) : tr("Game folder: ", "Папка игры: ") + game, w - 4), x + 2, y + h - 8, PLAIN, g.small);
        }
    }

    private void tiles(Ui g, int x, int y, int w, int h) {
        final int cw = 62, ch = 40;
        columns = Math.max(1, (w - 6) / cw);
        int rows = Math.max(1, (h - 2) / ch), total = (listing.entries.size() + columns - 1) / columns;
        if (reveal && chosen >= 0) scroll = Math.max(Math.min(scroll, chosen / columns), chosen / columns - rows + 1);
        reveal = false;
        scroll = Math.max(0, Math.min(scroll, total - rows));
        g.clip(x + 1, y + 1, w - 2, h - 2);
        for (int i = scroll * columns; i < Math.min(listing.entries.size(), (scroll + rows) * columns); i++) {
            final int id = i;
            Disk.Entry e = listing.entries.get(i);
            int cx = x + 2 + i % columns * cw, cy = y + 2 + (i / columns - scroll) * ch;
            if (i == chosen || g.over(cx, cy, cw, ch - 2)) g.rect(cx, cy, cw - 1, ch - 2, i == chosen ? 0x264A66 : 0x292929);
            icon(g, e, cx + (cw - 24) / 2, cy + 2, 1.5);
            String n = RecipesView.fit(g, e.name, cw - 4);
            g.text(n, cx + (cw - g.wide(n, g.small)) / 2, cy + 29, 0xD8D8D8, g.small);
            g.zone(cx, cy, cw, ch - 2, () -> click(id), tip(e));
        }
        g.unclip();
        bar(g, x + w - 4, y + 1, h - 2, scroll, rows, total);
    }

    private void list(Ui g, int x, int y, int w, int h) {
        double u = g.small / (double) g.scale;
        String[] names = {tr("Name", "Имя"), tr("Size", "Размер"), tr("Modified", "Изменён")};
        // The dates take what they need; on a small window the sizes keep their place.
        int dateW = (int) Math.min(g.wide("0000-00-00 00:00", g.small) + 8, w * 0.42), sizeW = (int) g.wide("999.9 KB", g.small) + 4;
        double[] at = {x + 16, x + w - dateW - sizeW - 4, x + w - dateW - 2};
        g.rect(x + 1, y + 1, w - 2, 11, 0x303030);
        for (int i = 0; i < 3; i++) {
            final int by = i;
            g.text(names[i] + (sort == i ? reversed ? " ^" : " v" : ""), at[i], y + 6.5 - 3.5 * u, sort == i ? 0xD8D8D8 : 0x8C8C8C, g.small);
            g.zone(at[i] - 2, y + 1, i == 0 ? at[1] - at[0] : i == 1 ? sizeW : dateW, 11, () -> {
                reversed = sort == by && !reversed;
                sort = by;
                if (entry() != null) select = entry().name;
                list();
            });
        }
        int rows = Math.max(1, (h - 14) / 12), total = listing.entries.size();
        if (reveal && chosen >= 0) scroll = Math.max(Math.min(scroll, chosen), chosen - rows + 1);
        reveal = false;
        scroll = Math.max(0, Math.min(scroll, total - rows));
        for (int i = scroll; i < Math.min(total, scroll + rows); i++) {
            final int id = i;
            Disk.Entry e = listing.entries.get(i);
            double cy = y + 13 + (i - scroll) * 12, ty = cy + 6 - 3.5 * u;
            if (i == chosen || g.over(x + 1, cy, w - 6, 12)) g.rect(x + 1, cy, w - 6, 12, i == chosen ? 0x264A66 : 0x292929);
            icon(g, e, x + 3, cy + 1, 0.625);
            g.text(RecipesView.fit(g, e.name, at[1] - at[0] - 6), at[0], ty, 0xD8D8D8, g.small);
            if (!e.dir) g.text(Disk.size(e.size), at[1], ty, 0x8C8C8C, g.small);
            g.text(RecipesView.fit(g, Disk.date(e.time), dateW - 6), at[2], ty, 0x8C8C8C, g.small);
            g.zone(x + 1, cy, w - 6, 12, () -> click(id), tip(e));
        }
        bar(g, x + w - 4, y + 13, h - 14, scroll, rows, total);
    }

    private static void bar(Ui g, double x, double y, double h, int at, int shown, int total) {
        if (total <= shown) return;
        double th = Math.max(12, h * shown / total);
        g.rect(x, y + (h - th) * at / (total - shown), 3, th, 0x5E5E5E);
    }

    private void preview(Ui g, int x, int y, int w, int h) {
        RecipesView.pane(g, x, y, w, h);
        Disk.Entry e = entry();
        if (e == null) return;
        double u = g.small / (double) g.scale;
        g.clip(x + 1, y + 1, w - 2, h - 2);
        Preview v = preview;
        if (v != null && v.lines != null) {
            int room = w - 8;
            if (wrapped == null || wrappedWidth != room) {
                wrapped = new ArrayList<>();
                wrappedWidth = room;
                for (String line : v.lines) {
                    if (wrapped.size() > 2000) break;
                    int from = 0;
                    do {
                        int to = from;
                        for (double used = 0; to < line.length() && used + g.art.advance(line.charAt(to)) * u <= room; to++) used += g.art.advance(line.charAt(to)) * u;
                        to = Math.max(to, Math.min(line.length(), from + 1));
                        wrapped.add(line.substring(from, to));
                        from = to;
                    } while (from < line.length() && wrapped.size() <= 2000);
                }
            }
            int shown = Math.max(1, (int) ((h - 6) / (10 * u)));
            previewScroll = Math.max(0, Math.min(previewScroll, wrapped.size() - shown));
            for (int i = 0; i < shown && previewScroll + i < wrapped.size(); i++) {
                String s = wrapped.get(previewScroll + i);
                int[] c = Syntax.colors(v.language, s);
                double cx = x + 4;
                for (int a = 0, b; a < s.length(); a = b) {
                    for (b = a + 1; b < s.length() && c[b] == c[a]; b++) ;
                    cx += g.text(s.substring(a, b), cx, y + 4 + i * 10 * u, c[a], g.small);
                }
            }
        } else {
            double cy = y + 8;
            if (v != null && v.sprite != null) {
                double k = Math.min(84, w - 8) / (double) Math.max(v.sprite.w, v.sprite.h);
                g.picture(v.sprite, x + (w - v.sprite.w * k) / 2, cy, v.sprite.w * k, v.sprite.h * k);
                cy += v.sprite.h * k + 6;
            } else {
                icon(g, e, x + (w - 32) / 2, cy, 2);
                cy += 38;
            }
            String[] t = {e.name, about(e), v != null && v.width > 0 ? v.width + " x " + v.height : "", Disk.date(e.time)};
            for (int i = 0; i < t.length; i++) {
                if (t[i].isEmpty()) continue;
                String s = RecipesView.fit(g, t[i], w - 8);
                g.text(s, x + (w - g.wide(s, g.small)) / 2, cy, i == 0 ? 0xD8D8D8 : 0x8C8C8C, g.small);
                cy += 10 * u + 1;
            }
        }
        g.unclip();
    }

    void strip(Ui g, int x, int y, int w) {
        if (remote) {
            sftp.strip(g, x, y, w);
            return;
        }
        if (asking != NONE) {
            String name = asking == FOLDER ? "" : subject.getFileName().toString();
            String q = asking == DELETE ? tr("Delete ", "Удалить ") + name + tr("? It goes to " + Disk.TRASH, "? Уйдёт в " + Disk.TRASH)
                    : asking == RENAME ? tr("New name:", "Новое имя:") : asking == COPY ? tr("Copy to:", "Копировать в:") : tr("Folder name:", "Имя папки:");
            double qw = Math.min(g.wide(q, g.small), w - 56), fw = asking == DELETE ? 0 : w - 66 - qw;
            double left = x + (w - qw - fw - 60) / 2;
            g.text(RecipesView.fit(g, q, qw + 1), left, y + 11 - 3.5 * g.small / g.scale, asking == DELETE ? WARN : 0xD8D8D8, g.small);
            if (asking != DELETE) field.draw(g, left + qw + 4, y + 4, fw, 14, null, g.focus == field, false);
            int bx = (int) (left + qw + fw) + 8;
            g.button("cancel", bx, y, () -> asking = NONE, tr("No", "Нет"), "Esc");
            g.button("apply", bx + 26, y, this::answer, tr("Yes", "Да"), "Enter");
            return;
        }
        boolean one = entry() != null && !busy;
        int bx = x + (w - 12 * 26 - 6) / 2;
        g.button("back", bx, y, back.isEmpty() ? null : this::historyBack, tr("Back", "Назад"), "Alt+Left");
        g.button("forward", bx += 26, y, forward.isEmpty() ? null : this::historyForward, tr("Forward", "Вперёд"), "Alt+Right");
        g.button("search", bx += 26, y, this::search, tr("Filter by name", "Фильтр по имени"), "Ctrl+F");
        g.button("edit", bx += 26, y, editable() ? this::edit : null, tr("Open in the editor", "Открыть в редакторе"), "Enter");
        g.button("rename", bx += 26, y, one ? () -> ask(RENAME) : null, tr("Rename", "Переименовать"), "F2");
        g.button("path", bx += 26, y, this::copyPath, tr("Copy the path", "Скопировать путь"), "Ctrl+C");
        g.button("duplicate", bx += 26, y, one ? () -> ask(COPY) : null, tr("Copy", "Копировать"), null);
        g.button("newfolder", bx += 26, y, busy ? null : () -> ask(FOLDER), tr("New folder", "Новая папка"), null);
        g.button("open", bx += 26, y, this::openInSystem, tr("Show in the system's file manager", "Показать в файловом менеджере"), null);
        g.button("delete", bx += 36, y, one ? () -> ask(DELETE) : null, tr("Delete", "Удалить"), "Delete");
        g.button("undo", bx += 26, y, !undo.isEmpty() && !busy ? this::undoLast : null, tr("Undo", "Отменить"), "Ctrl+Z");
        g.button("cancel", bx += 26, y, () -> g.close = true, tr("Close", "Закрыть"), "Esc");
    }
}
