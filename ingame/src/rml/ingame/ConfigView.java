package rml.ingame;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** The config section: a text editor for the file chosen in Files. */
final class ConfigView {
    private static final int BAD = 0xFF6B6B, PLAIN = 0xA8A8A8, WARN = 0xF0C060, GOOD = 0x9CE07A;
    private static final int NONE = 0, DISCARD = 1, ANYWAY = 2, RELOAD = 3;

    private static final class Doc {
        TextFile file;
        CodeArea area;
        /** The text as it is on the disk. */
        String saved;
        private int seen = -1;
        private boolean dirty;
        Syntax.Problem problem;
        private int checked = -1;
        private long changedAt;
        private int was = -1;

        boolean dirty() {
            if (seen != area.version) {
                seen = area.version;
                dirty = !area.text().equals(saved);
            }
            return dirty;
        }

        /** Checks the text once it has rested for a moment. */
        void check(boolean now) {
            if (was != area.version) {
                was = area.version;
                changedAt = System.currentTimeMillis();
            }
            if (checked == area.version || !now && checked >= 0 && System.currentTimeMillis() - changedAt < 300) return;
            checked = area.version;
            problem = file.readOnly() ? null : Syntax.check(area.language, area.text(), saved);
            area.wrong = problem == null ? -1 : problem.line;
        }
    }

    private final Ui ui;
    private final Work work = new Work();
    private final Map<Path, Doc> docs = new LinkedHashMap<>();
    private Doc doc;
    /** The copies of servers' files among what is open. */
    private final Map<Path, Remote.Link> links = new java.util.HashMap<>();
    private Path loading;
    private final Editor search = new Editor(false);
    private boolean searching, saving, hooked;
    private int question = NONE;
    private String message;
    private int messageColor;
    private long messageUntil;

    ConfigView(Ui ui) { this.ui = ui; }

    private static String tr(String en, String ru) { return RecipesView.tr(en, ru); }

    private void say(int color, String text) {
        message = text;
        messageColor = color;
        messageUntil = System.currentTimeMillis() + 6000;
        Hooks.debug("config says: " + text);
    }

    /** The names of the files with changes that are not saved. */
    List<String> unsaved() {
        List<String> l = new ArrayList<>();
        for (Doc d : docs.values()) if (d.dirty()) l.add(d.file.path.getFileName().toString());
        return l;
    }

    /** Opens the file, keeping what was typed into it before and not saved. */
    void open(Path p) {
        question = NONE;
        Doc d = docs.get(p);
        if (d != null && d.dirty()) {
            doc = d;
            return;
        }
        load(p);
    }

    /** Opens a server's file. */
    void open(Remote.Link l) {
        Doc d = docs.get(l.local);
        if (d == null || !d.dirty()) links.put(l.local, l);
        open(l.local);
    }

    private void load(Path p) {
        loading = p;
        doc = null;
        message = null;
        final Remote.Link link = links.get(p);
        work.read(() -> {
            if (link != null) link.fetch();
            return TextFile.load(p);
        }, (f, e) -> {
            if (!p.equals(loading)) return;
            loading = null;
            if (e != null) {
                say(BAD, Work.why(e));
                return;
            }
            Doc d = new Doc();
            d.file = f;
            d.area = new CodeArea(Syntax.of(f.path.getFileName().toString()), f.text);
            d.area.locked = f.readOnly();
            d.saved = f.text;
            docs.put(p, d);
            doc = d;
            d.check(true);
            Hooks.debug("config opened " + f.path + " " + f.charset + (f.eol.equals("\r\n") ? " CRLF" : "") + (f.readOnly() ? " read only" : ""));
        });
    }

    /** A file or folder was renamed; what is open follows it. */
    void renamed(Path from, Path to) {
        for (Path p : new ArrayList<>(docs.keySet())) {
            if (!p.startsWith(from)) continue;
            Doc d = docs.remove(p);
            Path next = p.equals(from) ? to : to.resolve(from.relativize(p));
            if (d.dirty()) {
                try {
                    TextFile f = TextFile.load(next);
                    d.file = f;
                } catch (IOException e) {
                    Hooks.debug("config: " + e);
                }
                docs.put(next, d);
            } else if (d == doc) {
                load(next);
            }
        }
    }

    private void save(boolean anyway) {
        final Doc d = doc;
        if (d == null || saving || d.file.readOnly() || !d.dirty()) return;
        d.check(true);
        if (d.problem != null && !anyway) {
            question = ANYWAY;
            return;
        }
        question = NONE;
        saving = true;
        final String text = d.area.text();
        final Remote.Link link = links.get(path(d));
        work.write(() -> {
            if (link != null) link.save(d.file, text);
            else d.file.save(text);
            return true;
        }, (ok, e) -> {
            saving = false;
            if (e != null) {
                say(BAD, Work.why(e));
                if (e instanceof Disk.Refused && ((Disk.Refused) e).en.startsWith("The file changed")) question = RELOAD;
                return;
            }
            d.saved = text;
            d.seen = -1;
            say(GOOD, link != null ? tr("Saved on the server", "Сохранено на сервере")
                    : tr("Saved. The copy before: ", "Сохранено. Прежняя копия: ") + d.file.path.getFileName() + TextFile.BACKUP);
        });
    }

    /** The name the document is kept under. */
    private Path path(Doc d) {
        for (Map.Entry<Path, Doc> e : docs.entrySet()) if (e.getValue() == d) return e.getKey();
        return null;
    }

    /** If the game ends with changes in memory, they go next to their files, never over anything. */
    private void hook() {
        if (hooked) return;
        hooked = true;
        Runtime.getRuntime().addShutdownHook(new Thread(() -> {
            for (Doc d : new ArrayList<>(docs.values())) {
                if (!d.dirty()) continue;
                String name = d.file.path.getFileName() + ".rml-unsaved";
                for (int i = 1; i < 100; i++) {
                    try {
                        Files.write(d.file.path.resolveSibling(i == 1 ? name : name + i), d.area.text().getBytes(StandardCharsets.UTF_8), StandardOpenOption.CREATE_NEW);
                        break;
                    } catch (java.nio.file.FileAlreadyExistsException e) {
                        // The next number.
                    } catch (IOException e) {
                        System.err.println("[rml-ingame] unsaved changes of " + d.file.path + " are lost: " + e);
                        break;
                    }
                }
            }
        }, "rml-ingame unsaved"));
    }

    // Input

    void type(int cp) {
        if (doc == null) return;
        if (searching && ui.focus == search) {
            if (search.type(cp)) find();
        } else if (question == NONE) {
            doc.area.type(cp);
            if (!doc.area.locked) hook();
        }
    }

    private void find() {
        doc.area.find = search.text();
        doc.area.seek(false, true);
    }

    void key(int k, boolean ctrl, boolean shift) {
        if (doc == null) return;
        if (ctrl && k == Keys.S) save(question == ANYWAY);
        else if (ctrl && k == Keys.F) searchOn();
        else if (searching && ui.focus == search) {
            if (k == Keys.ENTER) doc.area.seek(shift, false);
            else if (search.key(k, ctrl, shift, Input.current, false)) find();
        } else if (question == NONE) {
            doc.area.key(k, ctrl, shift, Input.current);
            if (!doc.area.locked) hook();
        }
    }

    private void searchOn() {
        searching = true;
        search.selectAll();
        ui.focus = search;
        if (doc != null) doc.area.find = search.text();
    }

    private void searchOff() {
        searching = false;
        ui.focus = null;
        if (doc != null) doc.area.find = "";
    }

    /** Esc and the cross: closes the search or the question, asks about changes, else goes back to Files. */
    void cancel() {
        Remote.Link link = doc == null ? null : links.get(path(doc));
        if (loading != null && links.containsKey(loading)) {
            links.get(loading).remote.cancel();
            loading = null;
            ui.select(Ui.FILES);
        } else if (saving && link != null) link.remote.cancel();
        else if (searching) searchOff();
        else if (question != NONE) question = NONE;
        else if (doc != null && doc.dirty()) question = DISCARD;
        else ui.select(Ui.FILES);
    }

    private void confirm() {
        int q = question;
        question = NONE;
        if (doc == null) return;
        if (q == ANYWAY) save(true);
        else if (q == DISCARD || q == RELOAD) {
            Path p = path(doc);
            docs.remove(p);
            if (q == RELOAD) load(p);
            else {
                doc = null;
                ui.select(Ui.FILES);
            }
        }
    }

    void wheel(int notches) {
        if (doc != null) doc.area.wheel(notches);
    }

    // Drawing

    void draw(Ui g, int x, int y, int w, int h) {
        work.pump();
        if (doc == null) {
            RecipesView.pane(g, x, y, w, h);
            ItemView.centre(g, loading != null ? (links.containsKey(loading) ? tr("Downloading... Esc cancels", "Скачиваю... Esc — отмена") : tr("Reading...", "Читаю...")) : tr("Open a text file in Files", "Откройте текстовый файл в разделе «Файлы»"), x, y, w, h);
            if (message != null && System.currentTimeMillis() < messageUntil) g.text(RecipesView.fit(g, message, w - 8), x + 4, y + h - 9, messageColor, g.small);
            return;
        }
        final Doc d = doc;
        d.check(false);
        RecipesView.pane(g, x, y, w, 13);
        g.rect(x + 1, y + 1, w - 2, 11, 0x303030);
        double ty = y + 6.5 - 3.5 * g.small / g.scale;
        String right = d.file.binary ? tr("binary, read only", "двоичный, только чтение") : d.file.cut ? tr("over 1 MB, read only", "больше 1 МБ, только чтение")
                : (d.area.line() + 1) + ":" + (d.area.column() + 1);
        int color = d.file.readOnly() ? WARN : 0x8C8C8C;
        if (searching) {
            right = search.text().isEmpty() ? "" : d.area.position();
            color = 0x8C8C8C;
        } else if (d.problem != null) {
            right = tr("line ", "строка ") + (d.problem.line + 1) + ": " + tr(d.problem.en, d.problem.ru);
            color = BAD;
        }
        right = RecipesView.fit(g, right, w * 0.6);
        double rw = g.wide(right, g.small);
        g.text(right, x + w - 4 - rw, ty, color, g.small);
        Path p = d.file.path;
        String name = p.getFileName() + (d.dirty() ? " *" : "");
        if (p.getParent() != null && p.getParent().getFileName() != null) name = p.getParent().getFileName() + "/" + name;
        Remote.Link link = links.get(path(d));
        if (link != null) name = link.label() + (d.dirty() ? " *" : "");
        double room = w - rw - 16 - (searching ? 110 : 0);
        g.text(RecipesView.fit(g, name, room), x + 4, ty, 0xD8D8D8, g.small);
        g.zone(x, y, Math.max(10, room), 13, null, new String[][] {{link != null ? link.label() : p.toString(), "AAAAAA"}, {d.file.charset.name() + (d.file.eol.equals("\r\n") ? " CRLF" : d.file.eol.equals("\r") ? " CR" : " LF"), "555555"}});
        if (searching) search.draw(g, x + w - 110 - rw - 8, y + 1, 108, 11, tr("Search", "Поиск"), g.focus == search, false);

        d.area.draw(g, x, y + 14, w, h - 26, g.focus == null && question == NONE);
        g.zone(x, y + 14, w - 5, h - 26, () -> {
            g.focus = null;
            g.press(d.area::point);
        });

        String t = message != null && System.currentTimeMillis() < messageUntil ? message : null;
        int c = messageColor;
        if (saving && link != null) {
            t = tr("Saving to the server... Esc cancels", "Сохраняю на сервер... Esc — отмена");
            c = WARN;
        }
        if (t == null) {
            List<String> u = unsaved();
            u.remove(p.getFileName().toString());
            c = u.isEmpty() ? PLAIN : WARN;
            t = !u.isEmpty() ? tr("Also not saved: ", "Ещё не сохранены: ") + String.join(", ", u) : "Ctrl+S " + tr("save", "сохранить") + ", Ctrl+F " + tr("search", "поиск") + ", Ctrl+Z / Ctrl+Y";
        }
        g.text(RecipesView.fit(g, t, w - 4), x + 2, y + h - 8, c, g.small);
    }

    void strip(Ui g, int x, int y, int w) {
        Doc d = doc;
        if (d == null) {
            g.button("cancel", x + w / 2 - 11, y, () -> g.close = true, tr("Close", "Закрыть"), "Esc");
            return;
        }
        if (question != NONE) {
            String q = question == DISCARD ? tr("Discard the changes?", "Отбросить изменения?")
                    : question == ANYWAY ? tr("There is an error. Save anyway?", "Есть ошибка. Всё равно сохранить?")
                    : tr("Changed on disk. Reload and drop your edits?", "Изменён на диске. Перечитать и бросить правки?");
            double room = w - 56;
            q = RecipesView.fit(g, q, room);
            double left = x + (w - g.wide(q, g.small) - 56) / 2;
            g.text(q, left, y + 11 - 3.5 * g.small / g.scale, question == ANYWAY ? WARN : 0xD8D8D8, g.small);
            int bx = (int) (left + g.wide(q, g.small)) + 6;
            g.button("cancel", bx, y, () -> question = NONE, tr("No", "Нет"), "Esc");
            g.button("apply", bx + 26, y, this::confirm, tr("Yes", "Да"), null);
            return;
        }
        boolean error = d.problem != null;
        int n = error ? 8 : 7, bx = x + (w - n * 26 + 4) / 2;
        g.button("search", bx, y, searching ? this::searchOff : this::searchOn, tr("Search", "Поиск"), "Ctrl+F");
        g.button("undo", bx += 26, y, d.area.canUndo() ? d.area::undo : null, tr("Undo", "Отменить"), "Ctrl+Z");
        g.button("redo", bx += 26, y, d.area.canRedo() ? d.area::redo : null, tr("Redo", "Вернуть"), "Ctrl+Y");
        g.button("copy", bx += 26, y, d.file.binary ? null : () -> {
            Input.current.copy(d.area.text());
            say(GOOD, tr("The text is copied", "Текст скопирован"));
        }, tr("Copy the whole file", "Скопировать весь файл"), null);
        g.button("reload", bx += 26, y, () -> {
            question = RELOAD;
            if (!d.dirty()) confirm();
        }, tr("Read the file again", "Перечитать файл"), null);
        if (error) g.button("warning", bx += 26, y, () -> d.area.show(d.problem.line), tr("Go to the error", "К ошибке"), null);
        g.button("cancel", bx += 26, y, this::cancel, d.dirty() ? tr("Discard", "Отбросить") : tr("Back to Files", "К файлам"), "Esc");
        g.button("apply", bx += 26, y, !saving && !d.file.readOnly() && d.dirty() ? () -> save(false) : null, tr("Save", "Сохранить"), "Ctrl+S");
    }
}
