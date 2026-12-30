package rml.ingame;

import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Callable;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;

/** The SFTP side of the files section: the saved connections and the server's folders. */
final class RemoteView {
    private static final int BAD = 0xFF6B6B, PLAIN = 0xA8A8A8, WARN = 0xF0C060, GOOD = 0x9CE07A;
    private static final int NONE = 0, RENAME = 1, FOLDER = 2, DELETE = 3, FORGET = 4;

    private final Ui ui;
    private final ConfigView config;
    private final Work work = new Work();
    /** Back to the local files. */
    private final Runnable leave;
    private Store store;
    private Path game, local;
    private final List<Sftp.Host> hosts = new ArrayList<>();
    private int picked = -1;
    private final Editor name = new Editor(false), host = new Editor(false), port = new Editor(false), user = new Editor(false),
            start = new Editor(false), path = new Editor(false), field = new Editor(false);
    /** Null while the list of connections is shown. */
    private Remote remote;
    private String dir;
    private Disk.Listing listing;
    /** The local files offered for upload, or null. */
    private Disk.Listing uploading;
    private int chosen = -1, scroll, asking = NONE;
    private String busy, message;
    private long busySince, messageUntil, clickedAt;
    private int messageColor, generation, clicked = -1;
    private final AtomicReference<Remote.Count> progress = new AtomicReference<>();

    RemoteView(Ui ui, ConfigView config, Runnable leave) {
        this.ui = ui;
        this.config = config;
        this.leave = leave;
    }

    private static String tr(String en, String ru) { return RecipesView.tr(en, ru); }

    private void say(int color, String text) {
        message = text;
        messageColor = color;
        messageUntil = System.currentTimeMillis() + 10000;
        Hooks.debug("sftp says: " + text);
    }

    /** @param localDir where downloads go and uploads come from */
    void open(Path gameDir, Path localDir) {
        game = gameDir;
        local = localDir;
        asking = NONE;
        uploading = null;
        if (store == null) {
            store = new Store(game.resolve(".rml-menu").resolve("sftp.snbt"));
            load();
        }
        if (remote != null && busy == null) list(dir);
    }

    private static String text(Map<String, Object> m, String key) { return m.get(key) instanceof String ? (String) m.get(key) : ""; }

    private void load() {
        hosts.clear();
        try {
            for (Map<String, Object> m : store.load()) {
                try {
                    hosts.add(Sftp.Host.of(text(m, "name"), text(m, "host"), text(m, "port"), text(m, "user"), text(m, "start")));
                } catch (Disk.Refused e) {
                    Hooks.debug("sftp: a saved connection is left out: " + e.en);
                }
            }
        } catch (ItemData.Problem e) {
            say(BAD, tr(e.en, e.ru));
        }
    }

    private void keep(List<Sftp.Host> next) {
        List<Map<String, Object>> l = new ArrayList<>();
        for (Sftp.Host h : next) l.add(Banner.map("name", h.name, "host", h.host, "port", h.port == 0 ? "" : Integer.toString(h.port), "user", h.user, "start", h.start));
        try {
            store.load();
            store.save(l);
            hosts.clear();
            hosts.addAll(next);
        } catch (ItemData.Problem e) {
            say(BAD, tr(e.en, e.ru));
        }
    }

    private void add() {
        try {
            Sftp.Host h = Sftp.Host.of(name.text(), host.text(), port.text(), user.text(), start.text());
            List<Sftp.Host> next = new ArrayList<>(hosts);
            picked = -1;
            for (int i = 0; i < next.size(); i++) if (next.get(i).name.equals(h.name)) picked = i;
            if (picked >= 0) next.set(picked, h);
            else {
                next.add(h);
                picked = next.size() - 1;
            }
            keep(next);
            ui.focus = null;
        } catch (Disk.Refused e) {
            say(BAD, Work.why(e));
        }
    }

    private void pick(int i) {
        long now = System.currentTimeMillis();
        boolean twice = i == picked && i == clicked && now - clickedAt < 500;
        clicked = i;
        clickedAt = now;
        picked = i;
        ui.focus = null;
        Sftp.Host h = hosts.get(i);
        name.set(h.name);
        host.set(h.host);
        port.set(h.port == 0 ? "" : Integer.toString(h.port));
        user.set(h.user);
        start.set(h.start);
        if (twice) connect();
    }

    /** Runs a job off the game's thread, with the busy line up; one at a time. */
    private <T> void run(String what, Callable<T> job, Consumer<T> then) {
        if (busy != null) return;
        busy = what;
        busySince = System.currentTimeMillis();
        progress.set(null);
        message = null;
        final int mine = ++generation;
        work.read(job, (v, e) -> {
            if (mine != generation) return;
            busy = null;
            if (e == null) {
                then.accept(v);
                return;
            }
            say(BAD, Work.why(e));
            if (remote != null && listing == null && !remote.connected()) remote = null;
        });
    }

    private void cancel() {
        generation++;
        busy = null;
        remote.cancel();
        say(WARN, tr("Cancelled, the connection is closed", "Отменено, соединение закрыто"));
        if (listing == null) remote = null;
    }

    private void connect() {
        if (picked < 0 || busy != null) return;
        remote = new Remote(hosts.get(picked));
        listing = null;
        dir = null;
        final Remote r = remote;
        final String from = r.host.start;
        run(tr("Connecting to ", "Подключаюсь к ") + r.host.name, () -> r.get().real(from), this::list);
    }

    private void disconnect() {
        if (remote != null) remote.cancel();
        generation++;
        busy = null;
        remote = null;
        listing = null;
        uploading = null;
        asking = NONE;
        ui.focus = null;
    }

    private void list(String to) {
        final Remote r = remote;
        run(tr("Reading the folder", "Читаю папку"), () -> {
            Sftp s = r.get();
            String real = s.real(to);
            return new Object[] {real, s.list(real, Disk.CAP)};
        }, v -> {
            String keep = entry() != null && v[0].equals(dir) ? entry().name : null;
            if (!v[0].equals(dir)) scroll = 0;
            dir = (String) v[0];
            listing = (Disk.Listing) v[1];
            chosen = -1;
            for (int i = 0; i < listing.entries.size(); i++) if (listing.entries.get(i).name.equals(keep)) chosen = i;
            path.set(dir);
            Hooks.debug("sftp " + dir + " " + listing.entries.size());
        });
    }

    /** A change on the server, then the folder again. */
    private void change(String what, Callable<String> job) {
        run(what, job, done -> {
            say(GOOD, done);
            list(dir);
        });
    }

    private Disk.Entry entry() { return listing == null || chosen < 0 || chosen >= listing.entries.size() ? null : listing.entries.get(chosen); }

    private String chosenPath() { return Sftp.join(dir, entry().name); }

    private void up() {
        if (dir != null && !dir.equals("/")) list(Sftp.parent(dir));
    }

    private void edit() {
        Disk.Entry e = entry();
        if (e == null || !e.file || busy != null) return;
        config.open(new Remote.Link(remote, chosenPath(), game));
        ui.select(Ui.CONFIG);
    }

    private void openEntry() {
        Disk.Entry e = entry();
        if (e == null) return;
        if (e.dir) list(chosenPath());
        else edit();
    }

    private void download() {
        Disk.Entry e = entry();
        if (e == null || !e.file) return;
        final Remote r = remote;
        final String from = chosenPath();
        final Path to = local;
        run(tr("Downloading ", "Скачиваю ") + e.name, () -> r.download(from, to, progress),
                p -> say(GOOD, tr("Downloaded to ", "Скачано в ") + p));
    }

    private void offerUpload() {
        final Path at = local;
        run(tr("Reading the local folder", "Читаю локальную папку"), () -> {
            Disk.Listing l = Disk.list(at, "", Disk.CAP);
            l.entries.removeIf(e -> !e.file);
            return l;
        }, l -> {
            uploading = l;
            chosen = -1;
            scroll = 0;
        });
    }

    private void upload(String file) {
        final Remote r = remote;
        final Path from = local.resolve(file);
        final String to = Sftp.join(dir, file);
        uploading = null;
        chosen = -1;
        change(tr("Uploading ", "Отправляю ") + file, () -> {
            try (InputStream in = Files.newInputStream(from)) {
                r.get().put(to, in, false);
            }
            return tr("Uploaded ", "Отправлено: ") + file;
        });
    }

    private void ask(int what) {
        if (busy != null || what != FOLDER && what != FORGET && entry() == null) return;
        asking = what;
        ui.focus = what == RENAME || what == FOLDER ? field : null;
        field.set(what == RENAME ? entry().name : "");
        field.selectAll();
    }

    private void answer() {
        final int what = asking;
        asking = NONE;
        ui.focus = null;
        if (what == FORGET) {
            if (picked >= 0 && picked < hosts.size()) {
                List<Sftp.Host> next = new ArrayList<>(hosts);
                next.remove(picked);
                picked = -1;
                keep(next);
            }
            return;
        }
        final Remote r = remote;
        final String typed = field.text(), at = dir, old = what == FOLDER ? null : chosenPath();
        if (what == DELETE) {
            change(tr("Deleting", "Удаляю"), () -> {
                r.get().delete(old);
                return tr("Deleted: ", "Удалено: ") + Sftp.last(old);
            });
            return;
        }
        try {
            // The same rule for a name as on the disk.
            Disk.child(game, typed);
        } catch (Disk.Refused e) {
            say(BAD, Work.why(e));
            return;
        }
        final String to = Sftp.join(at, typed);
        if (to.equals(old)) return;
        change(what == RENAME ? tr("Renaming", "Переименовываю") : tr("Creating the folder", "Создаю папку"), () -> {
            if (what == RENAME) r.get().rename(old, to);
            else r.get().mkdir(to);
            return (what == RENAME ? tr("Renamed to ", "Переименовано в ") : tr("Folder created: ", "Создана папка ")) + typed;
        });
    }

    // Input

    private boolean ours(Editor e) { return e == name || e == host || e == port || e == user || e == start || e == path || e == field; }

    void type(int cp) {
        if (ui.focus != null && ours(ui.focus)) ui.focus.type(cp);
    }

    boolean escape() {
        if (asking != NONE) asking = NONE;
        else if (busy != null) cancel();
        else if (uploading != null) {
            uploading = null;
            chosen = -1;
        } else if (ui.focus == null || !ours(ui.focus)) return false;
        ui.focus = null;
        return true;
    }

    void key(int k, boolean ctrl, boolean shift) {
        if (asking != NONE) {
            if (k == Keys.ENTER) answer();
            else if (asking == RENAME || asking == FOLDER) field.key(k, ctrl, shift, Input.current, false);
        } else if (ui.focus != null && ours(ui.focus)) {
            if (k != Keys.ENTER) ui.focus.key(k, ctrl, shift, Input.current, false);
            else if (ui.focus == path) {
                ui.focus = null;
                list(path.text());
            } else add();
        } else if (remote == null) {
            if (k == Keys.ENTER) connect();
        } else if (busy == null && uploading == null && listing != null) {
            if (k == Keys.BACKSPACE) up();
            else if (k == Keys.ENTER) openEntry();
            else if (k == Keys.F2) ask(RENAME);
            else if (k == Keys.DELETE) ask(DELETE);
            else if ((k == Keys.UP || k == Keys.DOWN) && !listing.entries.isEmpty()) {
                chosen = Math.max(0, Math.min(listing.entries.size() - 1, chosen + (k == Keys.UP ? -1 : 1)));
                reveal = true;
            }
        }
    }

    private boolean reveal;

    void wheel(int notches) { scroll -= notches * 3; }

    private void click(int i) {
        long now = System.currentTimeMillis();
        boolean twice = i == clicked && now - clickedAt < 500 && i == chosen;
        clicked = i;
        clickedAt = now;
        ui.focus = null;
        asking = NONE;
        chosen = i;
        if (twice) {
            clicked = -1;
            openEntry();
        }
    }

    // Drawing

    private void button(Ui g, String t, double x, double y, double w, Runnable click) {
        g.rect(x, y, w, 13, 0);
        g.rect(x + 1, y + 1, w - 2, 11, click == null ? 0x3A3A3A : g.over(x, y, w, 13) ? 0x7F88BF : 0x6F6F6F);
        String s = RecipesView.fit(g, t, w - 4);
        g.text(s, x + (w - g.wide(s, g.small)) / 2, y + 6.5 - 3.5 * g.small / g.scale, click == null ? 0x777777 : 0xFFFFFF, g.small);
        g.zone(x, y, w, 13, click);
    }

    private void status(Ui g, int x, int y, int w, String otherwise, int color) {
        String t = otherwise;
        if (busy != null) {
            Remote.Count c = progress.get();
            long s = (System.currentTimeMillis() - busySince) / 1000;
            t = busy + "... " + (c != null ? Disk.size(c.n) + ", " : "") + s + tr(" s", " с");
            color = WARN;
            button(g, tr("Cancel", "Отмена"), x + w - 46, y - 2, 46, this::cancel);
            w -= 50;
        } else if (message != null && System.currentTimeMillis() < messageUntil) {
            t = message;
            color = messageColor;
        }
        g.text(RecipesView.fit(g, t, w - 4), x + 2, y + 1, color, g.small);
    }

    void draw(Ui g, int x, int y, int w, int h) {
        work.pump();
        if (remote == null) hosts(g, x, y, w, h);
        else browser(g, x, y, w, h);
    }

    private void hosts(Ui g, int x, int y, int w, int h) {
        String back = tr("Local files", "Локальные файлы");
        double lb = Math.max(90, g.wide(back, g.small) + 6);
        button(g, back, x, y, lb, leave);
        g.text(RecipesView.fit(g, tr("SFTP through your ssh. Keys only, no passwords", "SFTP через ваш ssh. Только ключи, без паролей"), w - lb - 6), x + lb + 4, y + 3, 0x8C8C8C, g.small);
        int lw = w / 2 - 2, top = y + 17, ph = h - 17 - 11;
        RecipesView.pane(g, x, top, lw, ph);
        if (hosts.isEmpty()) ItemView.centre(g, tr("No connections yet", "Подключений пока нет"), x, top, lw, ph);
        int rows = Math.max(1, (ph - 2) / 12);
        scroll = Math.max(0, Math.min(scroll, hosts.size() - rows));
        for (int i = scroll; i < Math.min(hosts.size(), scroll + rows); i++) {
            final int id = i;
            double cy = top + 1 + (i - scroll) * 12;
            if (i == picked || g.over(x + 1, cy, lw - 2, 12)) g.rect(x + 1, cy, lw - 2, 12, i == picked ? 0x264A66 : 0x292929);
            g.text(RecipesView.fit(g, hosts.get(i).name, lw - 8), x + 4, cy + 3, 0xD8D8D8, g.small);
            g.zone(x + 1, cy, lw - 2, 12, () -> pick(id));
        }
        Editor[] fields = {name, host, port, user, start};
        String[] hints = {tr("Name", "Название"), tr("Host or ssh config alias", "Адрес или имя из ssh config"), tr("Port (empty: from config)", "Порт (пусто: из config)"),
                tr("User (empty: from config)", "Пользователь (пусто: из config)"), tr("Start folder (empty: home)", "Папка (пусто: домашняя)")};
        int fx = x + lw + 4, fw = w - lw - 4;
        for (int i = 0; i < 5; i++) {
            final Editor e = fields[i];
            e.draw(g, fx, top + i * 16, fw, 13, hints[i], g.focus == e, false);
        }
        int by = top + 81;
        String save = tr("Save", "Сохранить"), remove = tr("Remove", "Убрать"), link = tr("Connect", "Подключить");
        // each button as wide as its word needs, the rest shared
        double sw = g.wide(save, g.small), rw = g.wide(remove, g.small), cw = g.wide(link, g.small), spare = (fw - 4 - sw - rw - cw) / 3;
        sw += spare;
        rw += spare;
        button(g, save, fx, by, sw, host.text().trim().isEmpty() ? null : this::add);
        button(g, remove, fx + sw + 2, by, rw, picked < 0 ? null : () -> ask(FORGET));
        button(g, link, fx + sw + rw + 4, by, fw - sw - rw - 4, picked < 0 || busy != null ? null : this::connect);
        status(g, x, y + h - 9, w, tr("Connect once with ssh in a terminal to accept a new server's key", "Ключ нового сервера примите один раз через ssh в терминале"), PLAIN);
    }

    private void browser(Ui g, int x, int y, int w, int h) {
        boolean idle = busy == null && listing != null;
        button(g, "..", x, y, 16, idle && !dir.equals("/") ? this::up : null);
        path.draw(g, x + 18, y, w - 18, 13, null, g.focus == path, false);
        Disk.Entry e = entry();
        int bw = (w - 6) / 4;
        button(g, tr("Local files", "Локальные файлы"), x, y + 15, bw, leave);
        button(g, tr("Disconnect", "Отключиться"), x + bw + 2, y + 15, bw, this::disconnect);
        button(g, tr("Download", "Скачать"), x + 2 * (bw + 2), y + 15, bw, idle && uploading == null && e != null && e.file ? this::download : null);
        button(g, uploading != null ? tr("Back", "Назад") : tr("Upload...", "Отправить..."), x + 3 * (bw + 2), y + 15, bw,
                !idle ? null : uploading != null ? () -> {
                    uploading = null;
                    chosen = -1;
                    scroll = 0;
                } : this::offerUpload);
        int top = y + 30, ph = h - 30 - 11;
        RecipesView.pane(g, x, top, w, ph);
        Disk.Listing l = uploading != null ? uploading : listing;
        if (l == null) ItemView.centre(g, tr("Connecting...", "Подключаюсь..."), x, top, w, ph);
        else if (l.entries.isEmpty()) ItemView.centre(g, uploading != null ? tr("No files in the local folder", "В локальной папке нет файлов") : tr("Empty folder", "Пустая папка"), x, top, w, ph);
        else rows(g, l, x, top, w, ph);
        String about = uploading != null ? tr("Pick a file to send from ", "Выберите файл для отправки из ") + local
                : l != null && l.capped ? tr("Only the first " + l.entries.size() + " are shown", "Показаны только первые " + l.entries.size())
                : e != null ? e.name + (e.dir ? "" : "  " + Disk.size(e.size)) : tr("Downloads go to ", "Скачивается в ") + local;
        status(g, x, y + h - 9, w, about, PLAIN);
    }

    private void rows(Ui g, Disk.Listing l, int x, int y, int w, int h) {
        double u = g.small / (double) g.scale;
        int dateW = (int) Math.min(g.wide("0000-00-00 00:00", g.small) + 8, w * 0.42), sizeW = (int) g.wide("999.9 KB", g.small) + 4;
        int rows = Math.max(1, (h - 2) / 12), total = l.entries.size();
        if (reveal && chosen >= 0) scroll = Math.max(Math.min(scroll, chosen), chosen - rows + 1);
        reveal = false;
        scroll = Math.max(0, Math.min(scroll, total - rows));
        for (int i = scroll; i < Math.min(total, scroll + rows); i++) {
            final int id = i;
            Disk.Entry e = l.entries.get(i);
            double cy = y + 1 + (i - scroll) * 12, ty = cy + 6 - 3.5 * u;
            boolean on = uploading == null && i == chosen;
            if (on || g.over(x + 1, cy, w - 6, 12)) g.rect(x + 1, cy, w - 6, 12, on ? 0x264A66 : 0x292929);
            FilesView.icon(g, e, x + 3, cy + 1, 0.625);
            g.text(RecipesView.fit(g, e.name, w - dateW - sizeW - 26), x + 16, ty, 0xD8D8D8, g.small);
            if (!e.dir) g.text(Disk.size(e.size), x + w - dateW - sizeW - 4, ty, 0x8C8C8C, g.small);
            g.text(RecipesView.fit(g, Disk.date(e.time), dateW - 6), x + w - dateW - 2, ty, 0x8C8C8C, g.small);
            g.zone(x + 1, cy, w - 6, 12, uploading != null ? (busy == null ? () -> upload(e.name) : null) : () -> click(id));
        }
        if (total > rows) {
            double th = Math.max(12, (h - 2) * rows / total);
            g.rect(x + w - 4, y + 1 + (h - 2 - th) * scroll / (total - rows), 3, th, 0x5E5E5E);
        }
    }

    void strip(Ui g, int x, int y, int w) {
        if (asking != NONE) {
            boolean typing = asking == RENAME || asking == FOLDER;
            String q = asking == DELETE ? tr("Delete ", "Удалить ") + entry().name + tr("? There is no undo", "? Вернуть будет нельзя")
                    : asking == FORGET ? tr("Remove the saved connection?", "Убрать сохранённое подключение?")
                    : asking == RENAME ? tr("New name:", "Новое имя:") : tr("Folder name:", "Имя папки:");
            double qw = Math.min(g.wide(q, g.small), w - 56), fw = typing ? w - 66 - qw : 0;
            double left = x + (w - qw - fw - 60) / 2;
            g.text(RecipesView.fit(g, q, qw + 1), left, y + 11 - 3.5 * g.small / g.scale, asking == DELETE ? WARN : 0xD8D8D8, g.small);
            if (typing) field.draw(g, left + qw + 4, y + 4, fw, 14, null, g.focus == field, false);
            int bx = (int) (left + qw + fw) + 8;
            g.button("cancel", bx, y, () -> asking = NONE, tr("No", "Нет"), "Esc");
            g.button("apply", bx + 26, y, this::answer, tr("Yes", "Да"), "Enter");
            return;
        }
        if (remote == null) {
            g.button("cancel", x + w / 2 - 11, y, () -> g.close = true, tr("Close", "Закрыть"), "Esc");
            return;
        }
        boolean idle = busy == null && listing != null && uploading == null, one = idle && entry() != null;
        int bx = x + (w - 6 * 26 - 6) / 2;
        g.button("reload", bx, y, idle ? () -> list(dir) : null, tr("Read the folder again", "Перечитать папку"), null);
        g.button("edit", bx += 26, y, one && entry().file ? this::edit : null, tr("Open in the editor", "Открыть в редакторе"), "Enter");
        g.button("rename", bx += 26, y, one ? () -> ask(RENAME) : null, tr("Rename", "Переименовать"), "F2");
        g.button("newfolder", bx += 26, y, idle ? () -> ask(FOLDER) : null, tr("New folder", "Новая папка"), null);
        g.button("delete", bx += 36, y, one ? () -> ask(DELETE) : null, tr("Delete for good", "Удалить насовсем"), "Delete");
        g.button("cancel", bx += 26, y, () -> g.close = true, tr("Close", "Закрыть"), "Esc");
    }
}
