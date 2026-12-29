package rml.ingame;

import java.util.ArrayList;
import java.util.List;
import java.util.function.IntConsumer;

/** What the plainer sections share: fields, buttons, a searchable list, a status line. */
abstract class Page {
    static final int GOOD = 0x9CE07A, PLAIN = 0xA8A8A8, BAD = 0xFF6B6B, WARN = 0xF0C060;

    final Ui ui;
    final ItemView item;
    final RecipesView recipes;
    private final List<Editor> editors = new ArrayList<>();
    private int scroll;

    Page(Ui ui, ItemView item, RecipesView recipes) {
        this.ui = ui;
        this.item = item;
        this.recipes = recipes;
    }

    static String tr(String en, String ru) { return RecipesView.tr(en, ru); }

    Editor editor(String text) {
        Editor e = new Editor(false);
        e.set(text);
        editors.add(e);
        return e;
    }

    /** Whether the section can work in the running version; its tab is shown only then. */
    abstract boolean available();

    abstract void draw(Ui g, int x, int y, int w, int h);

    void open() {}

    void type(int cp) {
        if (!editors.contains(ui.focus)) return;
        ui.focus.type(cp);
        scroll = 0;
    }

    void key(int k, boolean ctrl, boolean shift) {
        if (editors.contains(ui.focus)) ui.focus.key(k, ctrl, shift, Input.current, false);
    }

    void wheel(int notches) { scroll -= notches * 3; }

    void top() { scroll = 0; }

    void field(Ui g, Editor e, double x, double y, double w, String hint) { e.draw(g, x, y, w, 13, hint, g.focus == e, false); }

    /** A button; off (greyed) without a click. */
    void button(Ui g, String t, double x, double y, double w, boolean on, Runnable click, String... why) {
        boolean over = g.over(x, y, w, 13), off = click == null;
        g.rect(x, y, w, 13, 0);
        g.rect(x + 1, y + 1, w - 2, 11, off ? 0x3A3A3A : on ? 0x8F7A30 : over ? 0x7F88BF : 0x6F6F6F);
        g.text(RecipesView.fit(g, t, w - 6), x + 4, y + 6.5 - 3.5 * g.small / g.scale, off ? 0x777777 : 0xFFFFFF, g.small);
        String[][] tip = new String[why.length][];
        for (int i = 0; i < why.length; i++) tip[i] = new String[] {why[i], "FF8080"};
        g.zone(x, y, w, 13, click, tip);
    }

    /** Rows of 11 points with a scroll bar; the wheel moves them. */
    void list(Ui g, double x, double y, double w, double h, List<String> rows, int chosen, IntConsumer pick) {
        RecipesView.pane(g, x, y, w, h);
        int fit = Math.max(1, (int) (h - 2) / 11);
        scroll = Math.max(0, Math.min(scroll, rows.size() - fit));
        for (int i = 0; i < fit && scroll + i < rows.size(); i++) {
            final int n = scroll + i;
            double ry = y + 1 + i * 11;
            if (n == chosen) g.rect(x + 1, ry, w - 2, 11, 0x4C6E9A);
            else if (g.over(x, ry, w, 11)) g.rect(x + 1, ry, w - 2, 11, 0x505050);
            g.text(RecipesView.fit(g, rows.get(n), w - 10), x + 4, ry + 2, 0xE0E0E0, g.small);
            g.zone(x, ry, w, 11, () -> pick.accept(n));
        }
        if (rows.size() > fit) {
            double th = Math.max(10, (h - 2) * fit / rows.size());
            g.rect(x + w - 3, y + 1 + (h - 2 - th) * scroll / (rows.size() - fit), 2, th, 0x6F6F6F);
        }
    }

    /** The message of the last action, else what the section says of itself. */
    void status(Ui g, int x, int y, int w, String otherwise, int color) {
        String t = item.message();
        if (t != null) color = item.messageColor();
        else t = otherwise;
        if (t != null) g.text(RecipesView.fit(g, t, w - 4), x + 2, y + 4, color, g.small);
    }

    /** Puts text on the clipboard. */
    void copy(String text) {
        Input.current.copy(text);
        item.say(GOOD, tr("Copied: ", "Скопировано: ") + text);
    }
}
