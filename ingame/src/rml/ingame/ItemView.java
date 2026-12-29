package rml.ingame;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicReference;

/** The item section: the held stack as fields, as code and as a tree, and the ways to change it. */
final class ItemView {
    private static final int ROW = 18, GOOD = 0x9CE07A, PLAIN = 0xA8A8A8, BAD = 0xFF6B6B, WARN = 0xF0C060;
    private static final long READ_EVERY = 100, WAIT = 4000, MERGE = 900;
    private static final int FIELDS = 0, CODE = 1, TREE = 2;

    private final RecipesView recipes;
    private final Ui ui;
    /** Set by the worker: a GameState, or the Throwable that says why there is none. */
    private final AtomicReference<Object> found = new AtomicReference<>();
    private boolean looking, reported;

    // What the game says, read a few times a second.
    private GameState game;
    private boolean inWorld, local, refused;
    private int slot;
    private Map<String, Object> held;
    private Rights rights = Rights.UNKNOWN;
    private String mode, refusal;
    private Object session;
    private long nextRead;

    // The draft: what the player has made of it. Null is an empty hand.
    private Map<String, Object> base, draft;
    private int baseSlot = -1;
    private boolean conflict;
    private Snbt.Bad broken;
    private String fieldError;
    private final ArrayDeque<String> undo = new ArrayDeque<>();
    private long lastEdit;
    private Editor lastEditor;

    // A change that was asked for and not seen yet.
    private Map<String, Object> wanted, before;
    private boolean byCommand;
    private int hadBefore;
    private long deadline;
    private String lastChat;

    private String message;
    private int messageColor;
    private long messageUntil;

    private int view = FIELDS;
    private final Editor search = new Editor(false), count = new Editor(false), damage = new Editor(false), name = new Editor(false), lore = new Editor(false), enchant = new Editor(false),
            code = new Editor(true);
    private final Tree tree = new Tree();
    private int scroll;
    private double pickerX;
    private List<Book.Item> items;
    private Book itemsOf;
    private String itemsFor;

    ItemView(Ui ui, RecipesView recipes) {
        this.ui = ui;
        this.recipes = recipes;
    }

    private static String tr(String en, String ru) { return RecipesView.tr(en, ru); }

    void open() {
        nextRead = 0;
        // As in the recipes, the first letter replaces the search kept from last time.
        search.selectAll();
        if (looking || game != null) return;
        looking = true;
        recipes.data.later(() -> {
            try {
                found.set(Adapter.find());
            } catch (Throwable t) {
                found.set(t);
            }
        });
    }

    private void fail(Throwable t) {
        game = null;
        if (!reported) {
            System.err.println("[rml-ingame] items cannot be read in this version: " + t);
            if (Hooks.debug) t.printStackTrace();
        }
        reported = true;
        found.set(t);
    }

    private void say(int color, String text) {
        message = text;
        messageColor = color;
        messageUntil = System.currentTimeMillis() + 6000;
        Hooks.debug("item says: " + text);
    }

    private void problem(Throwable t) {
        while (t.getCause() != null && !(t instanceof ItemData.Problem)) t = t.getCause();
        if (t instanceof ItemData.Problem) {
            say(BAD, tr(((ItemData.Problem) t).en, ((ItemData.Problem) t).ru));
            return;
        }
        System.err.println("[rml-ingame] the item could not be changed");
        t.printStackTrace();
        say(BAD, tr("That did not work in this version", "В этой версии это не получилось"));
    }

    // The game

    /** Reads the game; called on its thread while the menu is open. */
    private void read() throws Exception {
        long now = System.currentTimeMillis();
        if (now < nextRead) return;
        nextRead = now + READ_EVERY;
        boolean was = inWorld;
        inWorld = game.inWorld();
        if (!inWorld) {
            if (was) Hooks.debug("item state: not in a world");
            wanted = null;
            session = null;
            refused = false;
            return;
        }
        local = game.local();
        Object s = game.session();
        if (s != session) {
            session = s;
            refused = false;
        }
        mode = game.mode();
        slot = game.slot();
        Map<String, Object> h = game.held();
        Rights r = Rights.of(local, !local && "CREATIVE".equals(mode), local ? null : game.may("give"), refused);
        if (Hooks.debug && (!was || r != rights || !same(h, held))) {
            Hooks.debug("item state: " + (local ? "singleplayer" : "server") + ", " + mode + ", rights " + r + ", slot " + slot + ", held " + (h == null ? "nothing" : Snbt.line(h)));
        }
        rights = r;
        held = h;
        if (wanted != null) await(now);
        if (wanted != null) return;
        if (!dirty()) {
            conflict = false;
            if (baseSlot != slot || !same(base, held)) {
                undo.clear();
                load();
            }
        } else {
            conflict = baseSlot != slot || !same(base, held);
        }
    }

    private static boolean same(Object a, Object b) { return a == null ? b == null : a.equals(b); }

    private boolean dirty() { return broken != null || !same(draft, base); }

    @SuppressWarnings("unchecked")
    private static Map<String, Object> copy(Map<String, Object> m) { return m == null ? null : (Map<String, Object>) Snbt.copy(m); }

    private void load() {
        base = held;
        baseSlot = slot;
        draft = copy(held);
        broken = null;
        fieldError = null;
        conflict = false;
        show(null);
    }

    /** Looks for the effect of what was asked: the item itself, a refusal in the chat, or nothing. */
    private void await(long now) throws Exception {
        boolean there = same(held, wanted) || !same(held, before) && held != null && ItemData.id(held).equals(ItemData.id(wanted)) || byCommand && game.have(ItemData.id(wanted)) > hadBefore;
        if (there) {
            wanted = null;
            say(GOOD, same(held, before) ? tr("The server gave the item: look in your inventory", "Сервер выдал предмет: он в инвентаре") : tr("Done", "Готово"));
            load();
            return;
        }
        if (byCommand) for (String line : game.chat()) {
            if (line.equals(lastChat)) break;
            if (!Rights.refusal(line)) continue;
            refuse(line.replaceAll("§.", ""));
            return;
        }
        if (now < deadline) return;
        wanted = null;
        if (!byCommand) say(WARN, local ? tr("Not seen yet: a paused game changes it when it goes on", "Пока не видно: на паузе изменение придёт, когда игра продолжится") : tr("The server did not keep the change", "Сервер не сохранил изменение"));
        else if (rights == Rights.UNKNOWN) refuse(null);
        else say(BAD, tr("The server did not do it; its answer is in the chat", "Сервер этого не сделал; ответ в чате"));
    }

    /** Remembered until the player leaves the server, so that nobody hammers it with commands. */
    private void refuse(String line) {
        wanted = null;
        refused = true;
        refusal = line;
        nextRead = 0;
        say(BAD, line == null ? tr("The server did not answer: it seems you may not give items", "Сервер не ответил: похоже, у вас нет прав выдавать предметы") : tr("The server refused: ", "Сервер отказал: ") + line);
    }

    /** Why nothing can be changed, or null. */
    private String forbidden() {
        if (rights != Rights.NO) return null;
        if (refused) return tr("The server refused; editing is off until you join again", "Сервер отказал; правка выключена до следующего входа") + (refusal == null ? "" : ": " + refusal);
        return tr("You have no rights here: only operators edit and give items. Recipes work for everyone.", "Нет прав: менять и выдавать предметы могут только операторы. Рецепты доступны всем.");
    }

    private boolean locked() { return rights == Rights.NO || wanted != null; }

    private void apply() {
        if (locked() || conflict || draft == null || broken != null || fieldError != null) return;
        try {
            ItemData.check(draft);
            Map<String, Object> want = game.normal(draft);
            boolean direct = local || "CREATIVE".equals(mode);
            before = held;
            hadBefore = game.have(ItemData.id(want));
            if (direct) {
                game.set(slot, draft);
            } else {
                boolean replace = game.kind() == ItemData.Kind.MODERN ? Boolean.TRUE.equals(game.may("item")) : game.kind() == ItemData.Kind.MIDDLE && draft.get("id") instanceof String;
                String c = ItemData.command(game.kind(), game.kind() == ItemData.Kind.MODERN ? "@s" : game.player(), replace ? slot : -1, draft);
                ItemData.sendable(c, game.longest());
                List<String> chat = game.chat();
                lastChat = chat.isEmpty() ? null : chat.get(0);
                game.command(c);
                Hooks.debug("item command: /" + c);
            }
            byCommand = !direct;
            wanted = want;
            deadline = System.currentTimeMillis() + WAIT;
            nextRead = 0;
            Hooks.debug("item apply slot " + slot + ": " + Snbt.line(want));
        } catch (Throwable t) {
            problem(t);
        }
    }

    private void copyCommand() {
        try {
            ItemData.check(draft);
            // Selectors came with 1.4; in the versions with item names in commands they are what people paste.
            String to = game.kind() == ItemData.Kind.MODERN ? "@s" : draft.get("id") instanceof String ? "@p" : game.player();
            String c = "/" + ItemData.command(game.kind(), to, -1, draft);
            Input.current.copy(c);
            say(GOOD, tr("Copied: ", "Скопировано: ") + c);
        } catch (Throwable t) {
            problem(t);
        }
    }

    // Editing

    /** Keeps the state before a change; letters typed quickly into one field count as one change. */
    private void remember(Editor in) { remember(in, code.text()); }

    /** @param text the code as it was, which counts while it is not valid */
    private void remember(Editor in, String text) {
        long now = System.currentTimeMillis();
        if (in == null || in != lastEditor || now - lastEdit > MERGE) {
            undo.push(broken != null ? text : draft == null ? "" : Snbt.pretty(draft));
            while (undo.size() > 200) undo.removeLast();
        }
        lastEditor = in;
        lastEdit = now;
    }

    private void undo() {
        String now = broken != null ? code.text() : draft == null ? "" : Snbt.pretty(draft), t = undo.poll();
        // A wrong entry in a field never became part of the draft, but it is what is undone.
        if (fieldError == null) while (t != null && t.equals(now)) t = undo.poll();
        if (t == null) return;
        fieldError = null;
        lastEditor = null;
        parse(t);
        show(null);
        if (broken != null) {
            code.set(t);
            view = CODE;
        }
    }

    private void parse(String t) {
        try {
            draft = t.trim().isEmpty() ? null : Snbt.parse(t);
            broken = null;
            code.wrong = -1;
        } catch (Snbt.Bad e) {
            broken = e;
            code.wrong = Editor.line(t, e.at);
        }
    }

    /** Fills the fields from the draft, except the one being typed in. */
    private void show(Editor typing) {
        ItemData.Kind k = game.kind();
        if (typing != code) {
            code.set(draft == null ? "" : Snbt.pretty(draft));
            code.wrong = -1;
        }
        String[] t = draft == null ? new String[] {"", "", "", "", ""} : new String[] {"" + ItemData.count(draft), "" + ItemData.damage(k, draft), ItemData.name(k, draft), ItemData.lore(k, draft), ItemData.enchantments(k, draft)};
        Editor[] e = {count, damage, name, lore, enchant};
        for (int i = 0; i < e.length; i++) if (e[i] != typing) e[i].set(t[i]);
    }

    private void edited(Editor e, String old) {
        if (e == search) {
            scroll = 0;
            return;
        }
        String now = e.text();
        remember(e, old);
        if (e == code) {
            parse(now);
            if (broken == null) show(code);
            return;
        }
        Map<String, Object> d = copy(draft);
        ItemData.Kind k = game.kind();
        fieldError = null;
        try {
            if (e == count) ItemData.count(d, now);
            else if (e == damage) ItemData.damage(k, d, now);
            else if (e == name) ItemData.name(k, d, now);
            else if (e == lore) ItemData.lore(k, d, now);
            else ItemData.enchantments(k, d, now);
            draft = d;
            show(e);
        } catch (ItemData.Problem p) {
            fieldError = tr(p.en, p.ru);
        }
    }

    private void step(int by) {
        if (locked() || draft == null) return;
        remember(count);
        ItemData.Kind k = game.kind();
        Map<String, Object> d = copy(draft);
        d.put("Count", new Snbt.Num(Math.max(1, Math.min(64, ItemData.count(d) + by)), 'b'));
        draft = d;
        fieldError = null;
        show(null);
    }

    private void pick(Book.Item i) {
        if (locked() || broken != null) return;
        remember(null);
        Map<String, Object> d = draft == null ? ItemData.create(game.kind(), i.id) : copy(draft);
        if (draft != null) ItemData.item(game.kind(), d, i.id);
        draft = d;
        fieldError = null;
        show(null);
        Hooks.debug("item picked " + i.id + " " + i.name);
    }

    private boolean editable(Editor e) { return e == search || !locked() && (e == code || draft != null && broken == null); }

    void type(int cp) {
        Editor e = ui.focus;
        if (!usable() || e == null || !editable(e)) return;
        String old = e.text();
        if (e.type(cp)) edited(e, old);
    }

    void key(int k, boolean ctrl, boolean shift) {
        if (!usable()) return;
        if (ctrl && k == Keys.Z) {
            if (!locked()) undo();
            return;
        }
        if (ctrl && k == Keys.S) {
            apply();
            return;
        }
        Editor e = ui.focus;
        if (k == Keys.TAB && view == FIELDS) {
            Editor[] all = game.kind() == ItemData.Kind.OLD ? new Editor[] {search, count, damage} : new Editor[] {search, count, damage, name, lore, enchant};
            int at = java.util.Arrays.asList(all).indexOf(e);
            ui.focus = all[Math.floorMod(at + (shift ? -1 : 1), all.length)];
            ui.focus.selectAll();
            return;
        }
        if (e == null) return;
        if (k == Keys.ENTER && e == search) {
            if (items != null && !items.isEmpty()) pick(items.get(0));
            return;
        }
        String old = e.text();
        if (e.key(k, ctrl, shift, Input.current, !editable(e))) edited(e, old);
    }

    void wheel(int notches, double x) {
        if (view == CODE) code.wheel(notches);
        else if (view == TREE) tree.wheel(notches);
        else if (x >= pickerX) scroll -= notches * 2;
    }

    private boolean usable() { return game != null && inWorld; }

    boolean canUndo() { return usable() && !locked() && !undo.isEmpty(); }
    boolean canCopy() { return usable() && draft != null && broken == null && fieldError == null; }
    boolean canApply() { return canCopy() && !locked() && !conflict && dirty(); }
    boolean creates() { return base == null; }

    void undoClicked() { undo(); }
    void copyClicked() { copyCommand(); }
    void applyClicked() { apply(); }

    // Drawing

    void draw(Ui g, int x, int y, int w, int h) {
        Object f = found.get();
        if (game == null && f instanceof GameState) {
            game = (GameState) f;
            Hooks.debug("item adapter " + game.kind());
        }
        if (game != null) {
            try {
                read();
            } catch (Throwable t) {
                fail(t);
            }
        }
        if (game == null) {
            f = found.get();
            if (f instanceof Throwable && !reported) fail((Throwable) f);
            centre(g, f == null ? tr("Looking at the game...", "Смотрю, что в игре...") : tr("This version of the game is not supported here yet", "Эта версия игры здесь пока не поддерживается"), x, y, w, h);
            return;
        }
        if (!inWorld) {
            centre(g, tr("Enter a world to see and change the item in your hand", "Войдите в мир, чтобы увидеть и изменить предмет в руке"), x, y, w, h);
            return;
        }
        int bottom = y + h - 12;
        header(g, x, y, w);
        int by = y + 27, bh = bottom - 3 - by;
        if (view == FIELDS) fields(g, x, by, w, bh);
        else if (view == CODE) code.draw(g, x, by, w, bh, tr("An empty hand. Pick an item in Fields, or write { id: ..., Count: 1b }", "Рука пуста. Выберите предмет в полях или впишите { id: ..., Count: 1b }"), g.focus == code, !editable(code));
        else if (draft != null) tree.draw(g, ItemData.id(draft), draft, x, by, w, bh);
        else RecipesView.pane(g, x, by, w, bh);
        status(g, x, bottom, w);
    }

    private static void centre(Ui g, String t, int x, int y, int w, int h) {
        int size = g.wide(t, g.scale) <= w ? g.scale : g.small;
        g.text(t, x + (w - g.wide(t, size)) / 2, y + h / 2 - 4, 0xD8D8D8, size);
    }

    /** The book's entry for the draft; a worn tool is still that tool. */
    private Book.Item entry() {
        Book b = recipes.data.book;
        if (b == null || draft == null) return null;
        String id = ItemData.id(draft);
        int d = game.kind() == ItemData.Kind.MODERN ? 0 : ItemData.damage(game.kind(), draft);
        Book.Item i = d == 0 ? null : b.items.get(id + ":" + d);
        return i != null ? i : b.items.get(id);
    }

    private void header(Ui g, int x, int y, int w) {
        g.panel(x, y, w, 26);
        double right = x + w - 6;
        String[] tabs = {tr("Fields", "Поля"), tr("Code", "Код"), tr("Tree", "Дерево")};
        for (int i = 2; i >= 0; i--) {
            final int id = i;
            double tw = g.wide(tabs[i], g.small) + 10;
            right -= tw;
            textButton(g, tabs[i], right, y + 6, tw, view == i, () -> look(id));
            right -= 2;
        }
        double tx = x + 26, room = right - tx - 4;
        Book.Item e = entry();
        String n, id;
        if (draft == null) {
            n = tr("Empty hand", "Пустая рука");
            id = tr("slot ", "слот ") + (slot + 1);
        } else {
            n = ItemData.name(game.kind(), draft).replaceAll("§.", "");
            if (n.isEmpty() || !g.art.can(n)) n = e == null ? ItemData.id(draft) : RecipesView.name(g, e);
            id = (e == null ? ItemData.id(draft) : e.id) + ", " + tr("slot ", "слот ") + (slot + 1) + (dirty() ? tr(", not applied", ", не применено") : "");
        }
        if (e != null) recipes.picture(g, e, x + 6, y + 5);
        g.text(RecipesView.fit(g, n, room), tx, y + 6, 0x404040, g.small);
        g.text(RecipesView.fit(g, id, room), tx, y + 14, 0x707070, g.small);
    }

    private void look(int v) {
        if (broken != null) {
            say(BAD, tr("Correct the code first, or press Undo", "Сначала исправьте код или нажмите «Отменить»"));
            return;
        }
        view = v;
        ui.focus = v == CODE ? code : v == FIELDS ? search : null;
    }

    private static void textButton(Ui g, String t, double x, double y, double w, boolean on, Runnable click) {
        boolean over = g.over(x, y, w, 13);
        g.rect(x, y, w, 13, 0);
        g.rect(x + 1, y + 1, w - 2, 11, on ? 0x3A3A3A : over ? 0x7F88BF : 0x6F6F6F);
        g.text(t, x + 5, y + 6.5 - 3.5 * g.small / g.scale, 0xFFFFFF, g.small);
        g.zone(x, y, w, 13, click);
    }

    private void status(Ui g, int x, int y, int w) {
        if (conflict) {
            String keep = tr("Keep my edits", "Оставить правки"), take = tr("Show the held item", "Показать предмет в руке");
            double tw = g.wide(take, g.small) + 10, kw = g.wide(keep, g.small) + 10, bx = x + w - tw - kw - 2;
            g.text(RecipesView.fit(g, tr("Your hand has changed", "В руке уже другое"), bx - x - 6), x + 2, y + 4, WARN, g.small);
            textButton(g, keep, bx, y, kw, false, () -> {
                base = held;
                baseSlot = slot;
                conflict = false;
            });
            textButton(g, take, bx + kw + 2, y, tw, false, () -> {
                remember(null);
                load();
                say(PLAIN, tr("Undo brings your edits back", "«Отменить» вернёт ваши правки"));
            });
            return;
        }
        int color = PLAIN;
        String t = null;
        if (broken != null) {
            color = BAD;
            t = tr("Line ", "Строка ") + (code.wrong + 1) + ": " + tr(broken.en, broken.ru);
        } else if (fieldError != null) {
            color = BAD;
            t = fieldError;
        } else if (wanted != null) {
            t = tr("Waiting for the game...", "Жду ответа игры...");
        } else if (message != null && System.currentTimeMillis() < messageUntil) {
            color = messageColor;
            t = message;
        } else if (forbidden() != null) {
            color = BAD;
            t = forbidden();
        } else if (rights == Rights.UNKNOWN) {
            color = WARN;
            t = tr("The server does not say if you have rights; the usual /give is sent and its answer shown", "Сервер не сообщает о правах; уйдёт обычная /give, ответ появится здесь");
        } else if (!local && "CREATIVE".equals(mode)) {
            t = tr("Server, creative mode: changes go through the creative inventory", "Сервер, творческий режим: изменения идут через творческий инвентарь");
        } else if (!local) {
            t = tr("Server: you have the rights; the usual command is sent", "Сервер: права есть; отправляется обычная команда");
        } else {
            t = tr("Your own world: changes are saved with it", "Ваш мир: изменения сохранятся вместе с ним");
        }
        g.text(RecipesView.fit(g, t, w - 4), x + 2, y + 4, color, g.small);
    }

    private void fields(Ui g, int x, int y, int w, int h) {
        int pw = w >= 300 ? 150 : w / 2 - 3, lw = w - pw - 6;
        pickerX = x + lw + 3;
        picker(g, x + lw + 6, y, pw, h);
        RecipesView.pane(g, x, y, lw, h);
        ItemData.Kind k = game.kind();
        if (draft == null) {
            String[] t = {tr("Your hand is empty", "В руке ничего нет"), forbidden() != null ? "" : tr("Pick an item on the right:", "Выберите предмет справа:"),
                forbidden() != null ? "" : tr("it will appear in this slot", "он появится в этом слоте")};
            for (int i = 0; i < 3; i++) g.text(t[i], x + (lw - g.wide(t[i], g.small)) / 2, y + h / 2 - 14 + i * 10, i == 0 ? 0xD8D8D8 : 0x8C8C8C, g.small);
            return;
        }
        // In the game's smallest window the four rows just fit.
        double pitch = Math.max(23, Math.min(29, (h - 4) / 4.0)), fy = y + 4;
        int in = lw - 12, half = (in - 6) / 2;
        label(g, tr("Count", "Количество"), x + 6, fy);
        field(g, count, x + 6, fy + 9, half - 30, null);
        textButton(g, "-", x + 6 + half - 28, fy + 9, 13, false, () -> step(-1));
        textButton(g, "+", x + 6 + half - 14, fy + 9, 13, false, () -> step(1));
        label(g, k == ItemData.Kind.MODERN ? tr("Damage", "Износ") : tr("Damage or variant", "Износ или вариант"), x + 12 + half, fy);
        field(g, damage, x + 12 + half, fy + 9, half, null);
        if (k == ItemData.Kind.OLD) {
            note(g, tr("Items of this version have nothing else to change.", "Больше у предметов этой версии менять нечего."), x + 6, fy + 32, in);
            return;
        }
        fy += pitch;
        label(g, tr("Name", "Имя"), x + 6, fy);
        field(g, name, x + 6, fy + 9, in, tr("the usual name", "обычное имя"));
        fy += pitch;
        label(g, tr("Description, lines separated by |", "Описание, строки через |"), x + 6, fy);
        field(g, lore, x + 6, fy + 9, in, tr("none", "нет"));
        fy += pitch;
        label(g, tr("Enchantments", "Зачарования"), x + 6, fy);
        field(g, enchant, x + 6, fy + 9, in, "sharpness 5, unbreaking 3");
        if (fy + 60 < y + h) note(g, tr("Known: ", "Есть: ") + ItemData.someEnchantments(k), x + 6, fy + 28, in);
    }

    private static void label(Ui g, String t, double x, double y) { g.text(t, x, y, 0x8C8C8C, g.small); }

    private void field(Ui g, Editor e, double x, double y, double w, String hint) { e.draw(g, x, y, w, 13, hint, g.focus == e, !editable(e)); }

    /** Small text over several lines. */
    private static void note(Ui g, String t, double x, double y, double w) {
        StringBuilder line = new StringBuilder();
        for (String word : t.split(" ")) {
            if (line.length() > 0 && g.wide(line + " " + word, g.small) > w) {
                g.text(line, x, y, 0x707070, g.small);
                y += 8;
                line.setLength(0);
            }
            line.append(line.length() > 0 ? " " : "").append(word);
        }
        g.text(line, x, y, 0x707070, g.small);
    }

    private void picker(Ui g, int x, int y, int w, int h) {
        search.draw(g, x, y, w, 14, tr("Item: name or id", "Предмет: название или id"), g.focus == search, false);
        int top = y + 17, ph = h - 17;
        RecipesView.pane(g, x, top, w, ph);
        Book b = recipes.data.book;
        if (b == null) {
            String t = RecipesView.fit(g, recipes.state(), w - 8);
            g.text(t, x + (w - g.wide(t, g.small)) / 2, top + ph / 2 - 3, 0x8C8C8C, g.small);
            return;
        }
        if (items == null || itemsOf != b || !search.text().equals(itemsFor)) {
            itemsOf = b;
            items = b.searchAll(itemsFor = search.text());
            Hooks.debug("item search '" + itemsFor + "' " + items.size() + " found" + (items.isEmpty() ? "" : ", first " + items.get(0).id + " " + items.get(0).name));
        }
        int rows = Math.max(1, (ph - 2) / ROW), total = items.size();
        scroll = Math.max(0, Math.min(scroll, total - rows));
        double cw = w - 2 - (total > rows ? 4 : 0);
        Book.Item now = entry();
        g.clip(x + 1, top + 1, w - 2, ph - 2);
        for (int i = scroll; i < total && i < scroll + rows; i++) {
            final Book.Item it = items.get(i);
            double cy = top + 1 + (i - scroll) * ROW;
            if (it == now) g.rect(x + 1, cy, cw, ROW, 0x264A66);
            else if (g.over(x + 1, cy, cw, ROW)) g.rect(x + 1, cy, cw, ROW, 0x292929);
            recipes.picture(g, it, x + 2, cy + 1);
            g.text(RecipesView.fit(g, RecipesView.name(g, it), cw - 22), x + 20, cy + 6, locked() ? 0x8C8C8C : 0xD8D8D8, g.small);
            g.zone(x + 1, cy, cw, ROW, () -> pick(it), RecipesView.tip(g, it));
        }
        g.unclip();
        if (total == 0) {
            String t = tr("Nothing found", "Ничего не найдено");
            g.text(t, x + (w - g.wide(t, g.small)) / 2, top + ph / 2 - 3, 0x8C8C8C, g.small);
        }
        if (total > rows) {
            double track = ph - 2, th = Math.max(12, track * rows / total);
            g.rect(x + w - 4, top + 1 + (track - th) * scroll / (total - rows), 3, th, 0x5E5E5E);
        }
    }
}
