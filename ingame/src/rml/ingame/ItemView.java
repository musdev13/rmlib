package rml.ingame;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicReference;

/** The item section: the held stack as fields, as code and as a tree, and the ways to change it. */
final class ItemView {
    private static final int ROW = 18, GOOD = 0x9CE07A, PLAIN = 0xA8A8A8, BAD = 0xFF6B6B, WARN = 0xF0C060;
    private static final long READ_EVERY = 100, WAIT = 4000, MERGE = 900;
    private static final int FIELDS = 0, CODE = 1, TREE = 2, ENCH = 3;

    private final RecipesView recipes;
    private final Ui ui;
    /** Set by the worker: a GameState, or the Throwable that says why there is none. */
    private final AtomicReference<Object> found = new AtomicReference<>();
    private boolean looking, reported;

    // What the game says, read a few times a second.
    GameState game;
    boolean inWorld, local, refused;
    private int slot;
    private Map<String, Object> held;
    Rights rights = Rights.UNKNOWN;
    private String mode, refusal;
    private Object session;
    private long nextRead;

    /** The slot chosen in the inventory section, or -1 to follow the hand. */
    private int edit = -1;

    // Writes of slots: one at a time, and what was done, to take back.
    private Change pending;
    private Object world;
    private boolean pendingUndo, pendingCommand, keepExtras;
    private Runnable afterwards;
    final Change.History history = new Change.History();
    private final Editor wish = new Editor(false), level = new Editor(false);
    private String levelOf;
    private Map<String, String> enchantments;
    private long enchantmentsRead;
    private int chosenScroll, listScroll;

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
    private final Editor search = new Editor(false), count = new Editor(false), damage = new Editor(false), name = new Editor(false), lore = new Editor(false),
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

    /** Edit the slot; -1 follows the hand again. */
    void target(int slot) {
        if (edit == slot) return;
        edit = slot;
        draft = base = null;
        broken = null;
        fieldError = null;
        baseSlot = -1;
        undo.clear();
        nextRead = 0;
        if (view != CODE && view != TREE) view = FIELDS;
    }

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

    void say(int color, String text) {
        message = text;
        messageColor = color;
        messageUntil = System.currentTimeMillis() + 6000;
        Hooks.debug("item says: " + text);
    }

    void problem(Throwable t) {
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
            pending = null;
            history.in(null);
            return;
        }
        local = game.local();
        Object s = game.session();
        if (s != session) {
            session = s;
            refused = false;
        }
        mode = game.mode();
        Object here = game.world();
        // What was asked for in another world must not be taken back in this one.
        if (here != world) pending = null;
        world = here;
        history.in(world);
        slot = edit >= 0 ? edit : game.slot();
        Map<String, Object> h = game.get(slot);
        Rights r = Rights.of(local, !local && "CREATIVE".equals(mode), local ? null : game.may("give"), refused);
        if (Hooks.debug && (!was || r != rights || !same(h, held))) {
            Hooks.debug("item state: " + (local ? "singleplayer" : "server") + ", " + mode + ", rights " + r + ", slot " + slot + ", held " + (h == null ? "nothing" : Snbt.line(h)));
        }
        rights = r;
        held = h;
        heed(now);
        if (pending != null) finish(now);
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
        say(BAD, line == null ? Rights.unheeded(Recipes.russian) : tr("The server refused: ", "Сервер отказал: ") + line);
    }

    /** Why nothing can be changed, or null. */
    String forbidden() {
        if (rights != Rights.NO) return null;
        if (refused) return tr("The server refused; editing is off until you join again", "Сервер отказал; правка выключена до следующего входа") + (refusal == null ? "" : ": " + refusal);
        return Rights.denied(Recipes.russian);
    }

    private boolean locked() { return rights == Rights.NO || busy(); }

    boolean busy() { return wanted != null || pending != null; }

    boolean creative() { return !local && "CREATIVE".equals(mode); }

    private Slots.Way way(Map<String, Object> item) throws Exception {
        Boolean replace = null;
        if (!local && game.kind() == ItemData.Kind.MODERN) replace = Boolean.TRUE.equals(game.may("item")) || Boolean.TRUE.equals(game.may("replaceitem"));
        return Slots.way(game.kind(), local, creative(), replace, item == null || item.get("id") instanceof String);
    }

    /** Why these slots cannot be written here, or null. @param item what goes in or is taken out */
    String unable(Map<String, Object> item, int slots) {
        if (forbidden() != null) return forbidden();
        try {
            Slots.Way w = way(item);
            if (Slots.can(w, slots)) return null;
            return w == Slots.Way.NONE ? tr("On a server this version has no command that writes a slot; creative mode can", "На сервере в этой версии нет команды, меняющей слот; можно в творческом режиме")
                    : tr("Moving needs two commands on this server; if one failed, the item would be lost or doubled", "Перенос на сервере — это две команды: при сбое предмет пропал бы или задвоился");
        } catch (Exception e) {
            return tr("That did not work in this version", "В этой версии это не получилось");
        }
    }

    /** Starts a write of slots; {@code then} runs when it has been seen to work. */
    boolean run(Change c, Runnable then) { return run(c, then, false); }

    private boolean run(Change c, Runnable then, boolean undoing) {
        if (busy() || rights == Rights.NO) return false;
        try {
            Map<String, Object> item = c.want[0] != null ? c.want[0] : c.expect[0];
            String why = unable(item, c.slots.length);
            if (why != null) {
                say(BAD, why);
                return false;
            }
            boolean command = way(item) == Slots.Way.COMMAND;
            if (command) {
                if (!Objects.equals(game.get(c.slots[0]), c.expect[0])) {
                    finished(c, Change.changed(), undoing);
                    return false;
                }
                // What is taken out must be something the command can put back.
                if (c.expect[0] != null) line(c.slots[0], c.expect[0]);
                send(line(c.slots[0], c.want[0]));
            } else {
                game.change(c);
            }
            pending = c;
            pendingCommand = command;
            pendingUndo = undoing;
            afterwards = then;
            deadline = System.currentTimeMillis() + WAIT;
            nextRead = 0;
            Hooks.debug("item change " + (undoing ? "(undo) " : "") + Arrays.toString(c.slots) + ": " + (c.want[0] == null ? "nothing" : Snbt.line(c.want[0])));
            return true;
        } catch (Throwable t) {
            problem(t);
            return false;
        }
    }

    private String line(int slot, Map<String, Object> m) throws Exception {
        String c = ItemData.command(game.kind(), game.kind() == ItemData.Kind.MODERN ? "@s" : game.player(), slot, m, game.kind() == ItemData.Kind.MODERN && Boolean.TRUE.equals(game.may("item")));
        ItemData.sendable(c, game.longest());
        return c;
    }

    private void send(String c) throws Exception {
        List<String> chat = game.chat();
        lastChat = chat.isEmpty() ? null : chat.get(0);
        game.command(c);
        Hooks.debug("item command: /" + c);
    }

    private void finish(long now) throws Exception {
        Change c = pending;
        ItemData.Problem problem = null;
        if (pendingCommand) {
            Map<String, Object> is = game.get(c.slots[0]), w = c.want[0];
            if (w == null ? is == null : is != null && !is.equals(c.expect[0]) && ItemData.id(is).endsWith(ItemData.id(w)) && ItemData.count(is) == ItemData.count(w) || Objects.equals(is, w)) {
                c.after[0] = is;
            } else {
                for (String l : game.chat()) {
                    if (l.equals(lastChat)) break;
                    if (!Rights.refusal(l)) continue;
                    pending = null;
                    refuse(l.replaceAll("§.", ""));
                    return;
                }
                if (now < deadline) return;
                pending = null;
                if (rights == Rights.UNKNOWN) refuse(null);
                else say(BAD, tr("The server did not do it; its answer is in the chat", "Сервер этого не сделал; ответ в чате"));
                return;
            }
        } else {
            if (!c.done) return;
            problem = c.problem;
        }
        pending = null;
        finished(c, problem, pendingUndo);
    }

    private void finished(Change c, ItemData.Problem problem, boolean undoing) {
        if (problem != null) {
            String t = tr(problem.en, problem.ru);
            if (undoing) t = history.refused() ? tr("Given up: that change cannot be undone", "Пропущено: это изменение уже не отменить")
                    : tr("Not undone, the slot has changed. Undo again to skip it", "Не отменено: слот изменился. Ещё раз — пропустить");
            say(BAD, t);
            return;
        }
        if (undoing) history.undone();
        else history.add(c);
        say(GOOD, undoing ? tr("Undone", "Отменено") : tr("Done", "Готово"));
        if (afterwards != null) afterwards.run();
        nextRead = 0;
    }

    void undoChange() {
        Change c = history.undo();
        if (c != null) run(c, null, true);
    }

    String message() { return message != null && System.currentTimeMillis() < messageUntil ? message : null; }

    int messageColor() { return messageColor; }

    private void apply() {
        if (locked() || conflict || draft == null || broken != null || fieldError != null) return;
        try {
            ItemData.check(draft);
            Map<String, Object> want = game.normal(draft);
            if (unable(draft, 1) == null) {
                run(Change.one(slot, base, want), this::load);
                return;
            }
            if (slot != game.slot()) {
                say(BAD, unable(draft, 1));
                return;
            }
            before = held;
            hadBefore = game.have(ItemData.id(want));
            String c = ItemData.command(game.kind(), game.kind() == ItemData.Kind.MODERN ? "@s" : game.player(), -1, draft);
            ItemData.sendable(c, game.longest());
            send(c);
            byCommand = true;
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
        String[] t = draft == null ? new String[] {"", "", "", ""} : new String[] {"" + ItemData.count(draft), "" + ItemData.damage(k, draft), ItemData.name(k, draft), ItemData.lore(k, draft)};
        Editor[] e = {count, damage, name, lore};
        for (int i = 0; i < e.length; i++) if (e[i] != typing) e[i].set(t[i]);
    }

    private void edited(Editor e, String old) {
        if (e == search || e == wish) {
            if (e == search) scroll = 0;
            else listScroll = 0;
            return;
        }
        if (e == level) {
            try {
                level(levelOf, Integer.parseInt(e.text().trim()), e);
            } catch (NumberFormatException x) {
                // Still being typed.
            }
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
            if (e == count) ItemData.count(d, now, game.maxStack(d));
            else if (e == damage) ItemData.damage(k, d, now);
            else if (e == name) ItemData.name(k, d, now);
            else ItemData.lore(k, d, now);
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
        d.put("Count", new Snbt.Num(Math.max(1, Math.min(Math.max(game.maxStack(d), by > 0 ? ItemData.count(d) : 64), ItemData.count(d) + by)), 'b'));
        draft = d;
        fieldError = null;
        show(null);
    }

    private void pick(Book.Item i) {
        if (locked() || broken != null) return;
        remember(null);
        Map<String, Object> d = draft == null ? ItemData.create(game.kind(), i.id) : copy(draft);
        if (draft != null) {
            Book.Item was = entry();
            String old = ItemData.id(d);
            ItemData.Kind k = game.kind();
            Map<String, Object> probe = copy(d);
            ItemData.item(k, probe, i.id);
            // Another kind of the same number, such as wool of another colour, is the same type.
            if (ItemData.id(probe).equals(old) && was != null) d = probe;
            else ItemData.changed(k, d, i.id, keepExtras);
        }
        draft = d;
        fieldError = null;
        show(null);
        Hooks.debug("item picked " + i.id + " " + i.name);
    }

    private boolean editable(Editor e) { return e == search || e == wish || !locked() && (e == code || draft != null && broken == null); }

    /** Sets, adds or (level 0) removes one enchantment of the draft. */
    private void level(String id, int lvl, Editor typing) {
        if (locked() || draft == null || broken != null || id == null) return;
        ItemData.Kind k = game.kind();
        Map<String, Object> d = copy(draft);
        Map<String, Integer> m = Enchants.of(k, d);
        if (lvl <= 0 && typing != null) return;
        if (lvl <= 0) m.remove(id);
        else m.put(id, lvl);
        try {
            Enchants.set(k, d, m);
        } catch (ItemData.Problem p) {
            fieldError = tr(p.en, p.ru);
            return;
        }
        remember(typing);
        draft = d;
        fieldError = null;
        show(null);
        Hooks.debug("item enchantments " + ItemData.enchantments(k, draft));
    }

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
            Editor[] all = game.kind() == ItemData.Kind.OLD ? new Editor[] {search, count, damage} : new Editor[] {search, count, damage, name, lore};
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
        else if (view == ENCH) {
            if (x >= pickerX) listScroll -= notches * 2;
            else chosenScroll -= notches;
        }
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

    /** Takes up the adapter once it is found and reads the game's state, a few times a second. */
    void poll() {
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
    }

    // Commands of the other sections

    private int version = -2;

    /** The running version: as told by the game or its launch, else as near as the game's classes show it; -1 unknown. */
    int version() {
        if (version >= 0) return version;
        int v = Version.running();
        if (v < 0 && game != null) {
            if (game.kind() == ItemData.Kind.MODERN) v = Commands.FLAT;
            else if (game.kind() == ItemData.Kind.OLD) v = has("379") ? Version.of(1, 0, 0) : 0;
            // Since 1.8 a stack is saved with the text id.
            else if (has("minecraft:stone")) v = stoneByName() ? Commands.V8 : Version.of(1, 7, 2);
        }
        return version = v;
    }

    private boolean has(String id) {
        try {
            return game.normal(ItemData.create(game.kind(), id)) != null;
        } catch (Exception e) {
            return false;
        }
    }

    private boolean stoneByName() {
        try {
            return game.normal(ItemData.create(game.kind(), "minecraft:stone")).get("id") instanceof String;
        } catch (Exception e) {
            return false;
        }
    }

    /** The player's name, or null. */
    String name() {
        try {
            return game != null && inWorld ? game.player() : null;
        } catch (Exception e) {
            return null;
        }
    }

    /** Until when the chat is watched for a refusal of the last command. */
    private long watched;

    /** Why the command cannot be sent now; null if it can. */
    String blocked(String name) {
        if (game == null) return tr("Commands cannot be sent in this version: copy it", "В этой версии команду отсюда не отправить: скопируйте");
        if (!inWorld) return tr("Enter a world first", "Сначала войдите в мир");
        if (local && game.kind() == ItemData.Kind.OLD) return tr("Singleplayer of this version has no commands", "В одиночной игре этой версии команд нет");
        try {
            if (Rights.of(local, false, local ? null : game.may(name), refused) == Rights.NO) return tr("No rights for /", "Нет прав на /") + name;
        } catch (Exception e) {
            return tr("That did not work in this version", "В этой версии это не получилось");
        }
        return null;
    }

    /** Sends a command (without its slash) as the player; false if it was not sent. */
    boolean order(String line) {
        String name = line.split(" ")[0];
        String why = blocked(name);
        if (why != null) {
            say(BAD, why);
            return false;
        }
        try {
            ItemData.sendable(line, game.longest());
            send(line);
            watched = System.currentTimeMillis() + WAIT;
            say(GOOD, tr("Sent, the answer is in the chat: /", "Отправлено, ответ в чате: /") + line);
            return true;
        } catch (Throwable t) {
            problem(t);
            return false;
        }
    }

    private void heed(long now) throws Exception {
        if (now >= watched) return;
        for (String line : game.chat()) {
            if (line.equals(lastChat)) break;
            if (!Rights.refusal(line)) continue;
            watched = 0;
            // In the player's own world a refusal is of cheats being off, which the next command may not meet.
            if (local) say(BAD, line.replaceAll("§.", ""));
            else refuse(line.replaceAll("§.", ""));
            return;
        }
    }

    /** Reads the game for either section. @return false if it has drawn why there is nothing to show */
    boolean tick(Ui g, int x, int y, int w, int h) {
        poll();
        Object f;
        if (game == null) {
            f = found.get();
            if (f instanceof Throwable && !reported) fail((Throwable) f);
            centre(g, f == null ? tr("Looking at the game...", "Смотрю, что в игре...") : tr("This version of the game is not supported here yet", "Эта версия игры здесь пока не поддерживается"), x, y, w, h);
            return false;
        }
        if (!inWorld) centre(g, outside(), x, y, w, h);
        return inWorld;
    }

    private static String outside() { return tr("Enter a world to see and change your items", "Войдите в мир, чтобы увидеть и изменить свои предметы"); }

    void draw(Ui g, int x, int y, int w, int h) {
        if (!tick(g, x, y, w, h)) return;
        int bottom = y + h - 12;
        header(g, x, y, w);
        int by = y + 27, bh = bottom - 3 - by;
        if (view == ENCH && (draft == null || game.kind() == ItemData.Kind.OLD)) view = FIELDS;
        if (view == FIELDS) fields(g, x, by, w, bh);
        else if (view == ENCH) enchanting(g, x, by, w, bh);
        else if (view == CODE) code.draw(g, x, by, w, bh, tr("An empty hand. Pick an item in Fields, or write { id: ..., Count: 1b }", "Рука пуста. Выберите предмет в полях или впишите { id: ..., Count: 1b }"), g.focus == code, !editable(code));
        else if (draft != null) tree.draw(g, ItemData.id(draft), draft, x, by, w, bh);
        else RecipesView.pane(g, x, by, w, bh);
        status(g, x, bottom, w);
    }

    static void centre(Ui g, String t, int x, int y, int w, int h) {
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
        String[] tabs = {tr("Fields", "Поля"), tr("Code", "Код"), tr("Tree", "Дерево"), tr("Ench.", "Чары")};
        for (int i = game.kind() == ItemData.Kind.OLD || draft == null ? 2 : 3; i >= 0; i--) {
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
            n = edit < 0 ? tr("Empty hand", "Пустая рука") : tr("Empty slot", "Пустой слот");
            id = Slots.label(slot, Recipes.russian);
        } else {
            n = ItemData.name(game.kind(), draft).replaceAll("§.", "");
            if (n.isEmpty() || !g.art.can(n)) n = e == null ? ItemData.id(draft) : RecipesView.name(g, e);
            id = (e == null ? ItemData.id(draft) : e.id) + ", " + Slots.label(slot, Recipes.russian) + (dirty() ? tr(", not applied", ", не применено") : "");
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
        ui.focus = v == CODE ? code : v == FIELDS ? search : v == ENCH ? wish : null;
        if (v == ENCH) wish.selectAll();
    }

    static void textButton(Ui g, String t, double x, double y, double w, boolean on, Runnable click) {
        boolean over = g.over(x, y, w, 13);
        g.rect(x, y, w, 13, 0);
        g.rect(x + 1, y + 1, w - 2, 11, on ? 0x3A3A3A : over ? 0x7F88BF : 0x6F6F6F);
        g.text(t, x + 5, y + 6.5 - 3.5 * g.small / g.scale, 0xFFFFFF, g.small);
        g.zone(x, y, w, 13, click);
    }

    private void status(Ui g, int x, int y, int w) {
        if (conflict) {
            String keep = tr("Keep my edits", "Оставить правки"), take = tr("Show the slot's item", "Показать предмет слота");
            double tw = g.wide(take, g.small) + 10, kw = g.wide(keep, g.small) + 10, bx = x + w - tw - kw - 2;
            g.text(RecipesView.fit(g, tr("The slot has changed", "В слоте уже другое"), bx - x - 6), x + 2, y + 4, WARN, g.small);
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
        } else if (busy()) {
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
        picker(g, x + lw + 6, y, pw, h - 15);
        String keep = (keepExtras ? "[x] " : "[ ] ") + tr("Keep name and ench.", "Сохранять имя и чары");
        textButton(g, RecipesView.fit(g, keep, pw - 10), x + lw + 6, y + h - 13, pw, keepExtras, () -> keepExtras = !keepExtras);
        RecipesView.pane(g, x, y, lw, h);
        ItemData.Kind k = game.kind();
        if (draft == null) {
            String[] t = {edit < 0 ? tr("Your hand is empty", "В руке ничего нет") : tr("The slot is empty", "Слот пуст"), forbidden() != null ? "" : tr("Pick an item on the right:", "Выберите предмет справа:"),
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
        StringBuilder list = new StringBuilder();
        for (Map.Entry<String, Integer> e : Enchants.of(k, draft).entrySet()) list.append(list.length() > 0 ? ", " : "").append(enchantment(g, e.getKey())).append(' ').append(e.getValue());
        textButton(g, RecipesView.fit(g, list.length() > 0 ? list.toString() : tr("Choose...", "Выбрать..."), in - 10), x + 6, fy + 9, in, false, () -> look(ENCH));
    }

    Map<String, String> enchantments() {
        long now = System.currentTimeMillis();
        if (enchantments == null || now - enchantmentsRead > 3000) {
            enchantmentsRead = now;
            try {
                enchantments = Enchants.list(game.kind(), Live.languageAgain());
            } catch (ReflectiveOperationException e) {
                enchantments = new LinkedHashMap<>();
            }
        }
        return enchantments;
    }

    String enchantment(Ui g, String id) {
        String n = enchantments().get(id);
        return n != null && g.art.can(n) ? n : id;
    }

    /** The chosen ones with their levels on the left, all of the version on the right. */
    private void enchanting(Ui g, int x, int y, int w, int h) {
        int pw = w >= 300 ? 150 : w / 2 - 3, lw = w - pw - 6;
        pickerX = x + lw + 3;
        ItemData.Kind k = game.kind();
        final Map<String, Integer> chosen = Enchants.of(k, draft);
        RecipesView.pane(g, x, y, lw, h);
        if (chosen.isEmpty()) g.text(RecipesView.fit(g, tr("None yet: pick on the right", "Пока нет: выберите справа"), lw - 12), x + 6, y + 6, 0x8C8C8C, g.small);
        int rows = Math.max(1, (h - 4) / 16);
        chosenScroll = Math.max(0, Math.min(chosenScroll, chosen.size() - rows));
        int i = 0;
        for (Map.Entry<String, Integer> e : chosen.entrySet()) {
            int at = i++ - chosenScroll;
            if (at < 0 || at >= rows) continue;
            final String id = e.getKey();
            final int lvl = e.getValue();
            double cy = y + 3 + at * 16, right = x + lw - 4;
            textButton(g, "x", right - 13, cy, 13, false, () -> level(id, 0, null));
            textButton(g, "+10", right - 35, cy, 20, false, () -> level(id, Math.min(Enchants.most(k), lvl + 10), null));
            textButton(g, "+", right - 49, cy, 13, false, () -> level(id, Math.min(Enchants.most(k), lvl + 1), null));
            boolean typing = g.focus == level && id.equals(levelOf);
            if (!typing) {
                g.rect(right - 82, cy, 31, 13, 0x5E5E5E);
                g.rect(right - 81, cy + 1, 29, 11, 0);
                g.text("" + lvl, right - 78, cy + 4, 0xF0B866, g.small);
                g.zone(right - 82, cy, 31, 13, () -> {
                    levelOf = id;
                    level.set("" + lvl);
                    level.selectAll();
                    g.focus = level;
                });
            } else {
                field(g, level, right - 82, cy, 31, null);
            }
            textButton(g, "-", right - 97, cy, 13, false, () -> level(id, Math.max(1, lvl - 1), null));
            g.text(RecipesView.fit(g, enchantment(g, id), lw - 108), x + 6, cy + 4, 0xD8D8D8, g.small);
        }
        wish.draw(g, x + lw + 6, y, pw, 14, tr("Find an enchantment", "Найти зачарование"), g.focus == wish, false);
        int top = y + 17, ph = h - 17, lx = x + lw + 6;
        RecipesView.pane(g, lx, top, pw, ph);
        String q = Book.low(wish.text().trim());
        List<String> all = new ArrayList<>();
        for (Map.Entry<String, String> e : enchantments().entrySet()) if (!chosen.containsKey(e.getKey()) && (Book.low(e.getValue()).contains(q) || e.getKey().contains(q))) all.add(e.getKey());
        int fit = Math.max(1, (ph - 2) / 12);
        listScroll = Math.max(0, Math.min(listScroll, all.size() - fit));
        g.clip(lx + 1, top + 1, pw - 2, ph - 2);
        for (int n = listScroll; n < all.size() && n < listScroll + fit; n++) {
            final String id = all.get(n);
            double cy = top + 1 + (n - listScroll) * 12;
            if (g.over(lx + 1, cy, pw - 6, 12)) g.rect(lx + 1, cy, pw - 6, 12, 0x292929);
            g.text(RecipesView.fit(g, enchantment(g, id), pw - 12), lx + 4, cy + 3, locked() ? 0x8C8C8C : 0xD8D8D8, g.small);
            g.zone(lx + 1, cy, pw - 6, 12, () -> level(id, 1, null));
        }
        g.unclip();
        if (all.size() > fit) {
            double track = ph - 2, th = Math.max(12, track * fit / all.size());
            g.rect(lx + pw - 4, top + 1 + (track - th) * listScroll / (all.size() - fit), 3, th, 0x5E5E5E);
        }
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
