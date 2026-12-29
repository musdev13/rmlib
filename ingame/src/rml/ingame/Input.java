package rml.ingame;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;

/**
 * Decides which presses belong to the game. Keys the game holds when the menu opens get a synthetic release; keys
 * pressed (or released synthetically) behind the menu stay "eaten" until their real release, so none can stick.
 */
abstract class Input {
    static Input current;
    final Ui ui = new Ui();
    /** Held by the game: id -> scancode. */
    private final Map<Integer, Integer> held = new LinkedHashMap<>();
    private final Set<Integer> eaten = new HashSet<>();
    /** Pressed while the menu is open; only these may type, not the auto-repeat of a key held since before. */
    private final Set<Integer> own = new HashSet<>();
    private boolean tap, warned;
    /** Whether text that follows the last key press belongs in the menu. */
    boolean typing;
    private final int kind;

    Input(int kind) { this.kind = kind; }

    /** Tells the game that a key or button was released. */
    abstract void sendRelease(int id, int scan) throws Throwable;
    /** Frees the mouse for the menu. */
    abstract void grab() throws Throwable;
    /** Gives the mouse back in the state the game last asked for. Called with the menu already closed. */
    abstract void release() throws Throwable;

    /** The system's clipboard; null if it holds no text. */
    abstract String paste();
    abstract void copy(String text);

    private boolean owns(int[] either) { return own.contains(either[0]) || own.contains(either[1]); }

    /** Returns true if the event must not reach the game. */
    final boolean press(int id, int scan, boolean down, boolean repeat) throws Throwable {
        current = this;
        boolean hot = id == Keys.hotkey[kind], toggle = false, swallow;
        if (hot && down && !repeat) tap = true;
        else if (hot && !down) { toggle = tap; tap = false; }
        else if (down && !repeat) tap = false; // auto-repeat of a held key is not a new press

        if (down) {
            swallow = Hooks.open || repeat && eaten.contains(id);
            if (swallow) { if (!repeat) eaten.add(id); }
            else if (!repeat) held.put(id, scan);
            if (Hooks.open) {
                if (!repeat) own.add(id);
                typing = own.contains(id);
                ui.shift = owns(Keys.SHIFT[kind]);
                ui.alt = owns(Keys.ALT[kind]);
                if (id == Keys.ESC[kind]) toggle = !repeat && !ui.escape();
                else if (id == Keys.MOUSE) {
                    ui.click();
                    if (ui.close) toggle = true;
                    ui.close = false;
                } else if (id >= Keys.ONE[kind] && id < Keys.ONE[kind] + Ui.SECTIONS.length && owns(Keys.CTRL[kind])) {
                    ui.select(id - Keys.ONE[kind]);
                    typing = false;
                } else if (typing && !hot && Keys.edit(kind, id) >= 0) {
                    ui.key(Keys.edit(kind, id), owns(Keys.CTRL[kind]), owns(Keys.SHIFT[kind]));
                }
                if (owns(Keys.CTRL[kind])) typing = false;
            }
        } else {
            swallow = eaten.remove(id);
            if (id == Keys.MOUSE) ui.released();
            own.remove(id);
            held.remove(id);
        }
        if (!repeat) Hooks.debug((swallow ? "ate " : "game ") + id + (down ? " down" : " up"));
        if (toggle) toggle();
        return swallow;
    }

    private void toggle() throws Throwable {
        if (!Hooks.open) {
            if (!Hooks.drawable) {
                if (!warned) System.err.println("[rml-ingame] the game does not draw with OpenGL, the menu is unavailable");
                warned = true;
                return;
            }
            for (Map.Entry<Integer, Integer> e : new ArrayList<>(held.entrySet())) {
                sendRelease(e.getKey(), e.getValue());
                eaten.add(e.getKey());
                Hooks.debug("released " + e.getKey());
            }
            held.clear();
            own.clear();
            typing = false;
            grab();
            ui.opened();
            Hooks.open = true;
        } else {
            if (!ui.mayClose()) return;
            Hooks.open = false;
            release();
        }
        Hooks.debug("menu " + (Hooks.open ? "open" : "closed"));
    }
}
