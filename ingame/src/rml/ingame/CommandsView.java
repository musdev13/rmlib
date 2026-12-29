package rml.ingame;

import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

/** A generator of commands: what to make on the left, its details on the right, the command below. */
final class CommandsView extends Page {
    private static final String[][] TITLES = {{"give", "give"}, {"summon", "summon"}, {"effect", "effect"}, {"enchant", "enchant"}, {"particle", "particle"}, {"setblock", "setblock"}, {"banner", "флаг"}};
    private static final String[] FLAGS = {"NoAI", "Silent", "NoGravity", "Glowing", "Invulnerable", "PersistenceRequired"};
    private static final String[][] FLAG_NAMES = {{"No AI", "Без ИИ"}, {"Silent", "Тихий"}, {"No gravity", "Без гравитации"}, {"Glowing", "Свечение"}, {"Invulnerable", "Неуязвимый"}, {"Persistent", "Не исчезает"}};

    private int which = Commands.GIVE;
    private final Editor search = editor(""), id = editor(""), count = editor("1"), name = editor(""), enchantments = editor(""), x = editor("~"), y = editor("~1"), z = editor("~"),
            seconds = editor("30"), level = editor("1"), spread = editor("0.5"), data = editor("0"), amount = editor("20"), speed = editor("0.02");
    private final Set<String> flags = new LinkedHashSet<>();
    private boolean hide;
    private final Banner banner = new Banner();
    /** The layer whose pattern and colour are chosen; -1 is the base. */
    private int layer = -1;

    private static final List<String> BETA = java.util.Arrays.asList("flame heart note portal smoke largesmoke lava splash snowballpoof slime".split(" "));

    CommandsView(Ui ui, ItemView item, RecipesView recipes) { super(ui, item, recipes); }

    @Override boolean available() { return item.version() >= 0; }

    private static String own(String[] row) { return Recipes.russian ? row[2] : row[1]; }

    /** {value, English, Russian} for the generator chosen. */
    private List<String[]> choices(Ui g, int v) {
        switch (which) {
            case Commands.SUMMON: return Commands.table(Commands.ENTITIES, v);
            case Commands.EFFECT: return Commands.table(Commands.EFFECTS, v);
            case Commands.ENCHANT: return Commands.enchantments(v);
            case Commands.PARTICLE:
                List<String[]> p = Commands.table(Commands.PARTICLES, v);
                // Beta knows only some of them.
                if (v == 0) p.removeIf(r -> !BETA.contains(r[0]));
                return p;
            default:
                List<String[]> l = new ArrayList<>();
                Book b = recipes.data.book;
                if (b != null) for (Book.Item i : b.items.values()) l.add(new String[] {i.id, i.english, RecipesView.name(g, i)});
                return l;
        }
    }

    @Override void draw(Ui g, int px, int py, int w, int h) {
        int v = item.version();
        double bx = px, bw = (w - 6 * 2) / 7.0;
        for (int i = 0; i < TITLES.length; i++) {
            if (!shown(i, v)) continue;
            final int n = i;
            button(g, tr(TITLES[i][0], TITLES[i][1]), bx, py, bw, which == i, () -> choose(n));
            bx += bw + 2;
        }
        if (!shown(which, v)) which = Commands.GIVE;
        String line = null, problem = null;
        try {
            if (which == Commands.BANNER) banner(g, px, py + 16, w, h - 56);
            else form(g, v, px, py + 16, w, h - 56);
            line = command(v);
        } catch (ItemData.Problem p) {
            problem = tr(p.en, p.ru);
        }
        int cy = py + h - 38;
        boolean particle = which == Commands.PARTICLE;
        String copy = tr("Copy", "Копировать"), run = tr("Run", "Выполнить"), preview = tr("Preview", "Показать");
        // each button as wide as its word needs; the line of the command takes what is left
        int cw = (int) Math.max(60, g.wide(copy, g.small) + 7), rw = (int) Math.max(60, g.wide(run, g.small) + 7);
        int pw = particle ? (int) Math.max(60, g.wide(preview, g.small) + 7) : 0;
        int pane = w - cw - rw - pw - (particle ? 8 : 6);
        RecipesView.pane(g, px, cy, pane, 24);
        String shown = line != null ? "/" + line : problem;
        int color = line != null ? 0xE0E0E0 : WARN;
        int cut = shown.length();
        while (cut > 1 && g.wide(shown.substring(0, cut), g.small) > pane - 8) cut--;
        g.text(shown.substring(0, cut), px + 4, cy + 4, color, g.small);
        if (cut < shown.length()) g.text(RecipesView.fit(g, shown.substring(cut), pane - 8), px + 4, cy + 13, color, g.small);
        final String send = line;
        button(g, copy, px + pane + 4, cy + 5, cw, false, send == null ? null : () -> copy("/" + send));
        String why = send == null ? "" : item.blocked(Commands.NAMES[which]);
        button(g, run, px + pane + cw + 6, cy + 5, rw, false, why == null ? () -> item.order(send) : null,
                why == null || why.isEmpty() ? new String[0] : new String[] {why});
        if (particle) button(g, preview, px + w - pw, cy + 5, pw, false, item.inWorld && Particles.ready(item.game) && !Particles.unseen() ? this::preview : null);
        status(g, px, py + h - 12, w, send == null ? null : why, PLAIN);
    }

    /** Before 1.8 there is no command, but the particles themselves can be shown. */
    private boolean shown(int i, int v) { return Commands.has(i, v) || i == Commands.PARTICLE && v >= 0 && v < Commands.V8 && item.inWorld && Particles.ready(item.game); }

    /** Shows the chosen particle in front of the player, with the menu out of the way for a moment. */
    private void preview() {
        try {
            double s = Double.parseDouble(spread.text().trim()), fast = Double.parseDouble(Commands.speed(speed.text()));
            int n = Integer.parseInt(amount.text().trim());
            if (!(s >= 0 && s <= 100) || n < 1 || n > 1000 || id.text().isEmpty()) throw new NumberFormatException();
            Particles.Shot shot = Particles.aim(item.game, id.text(), n, s, fast);
            if (shot == null) item.say(BAD, tr("This cannot be shown here", "Это здесь не показать"));
            else ui.hide(3000, shot::burst);
        } catch (NumberFormatException | ItemData.Problem e) {
            item.say(BAD, tr("Choose a particle; check spread, speed and count", "Выберите частицу; проверьте разброс, скорость и количество"));
        }
    }

    private void choose(int n) {
        if (which == n) return;
        which = n;
        id.set("");
        search.set("");
        top();
    }

    private String command(int v) throws ItemData.Problem {
        String to = Commands.self(v, item.name());
        switch (which) {
            case Commands.GIVE: return Commands.give(v, to, id.text(), count.text(), name.text(), enchantments.text());
            case Commands.SUMMON: return Commands.summon(v, id.text(), x.text(), y.text(), z.text(), name.text(), flags);
            case Commands.EFFECT: return Commands.effect(v, to, id.text(), seconds.text(), level.text(), hide);
            case Commands.ENCHANT: return Commands.enchant(v, to, id.text(), level.text());
            case Commands.PARTICLE:
                if (v < Commands.V8 && Particles.unseen()) throw new ItemData.Problem("No /particle; Alpha shows no preview", "Нет /particle; в Alpha нет показа");
                if (v < Commands.V8) throw new ItemData.Problem("No /particle here: preview only", "Нет /particle: только показ");
                return Commands.particle(v, id.text(), x.text(), y.text(), z.text(), spread.text(), speed.text(), amount.text());
            case Commands.SETBLOCK: return Commands.setblock(v, x.text(), y.text(), z.text(), id.text(), data.text());
            default: return banner.command(v, to);
        }
    }

    private void form(Ui g, int v, int px, int py, int w, int h) {
        field(g, search, px, py, 140, tr("Search", "Поиск"));
        String q = search.text().trim().toLowerCase(Locale.ROOT);
        final List<String[]> all = new ArrayList<>();
        List<String> rows = new ArrayList<>();
        int chosen = -1;
        for (String[] c : choices(g, v)) {
            if (!q.isEmpty() && !(c[0] + " " + c[1] + " " + c[2]).toLowerCase(Locale.ROOT).contains(q)) continue;
            if (c[0].equals(id.text())) chosen = all.size();
            all.add(c);
            rows.add(own(c));
        }
        list(g, px, py + 15, 140, h - 15, rows, chosen, n -> id.set(all.get(n)[0]));
        int rx = px + 146, ry = py, rw = w - 146;
        ry = row(g, "id", id, rx, ry, rw);
        if (which == Commands.GIVE) {
            ry = row(g, tr("Count", "Кол-во"), count, rx, ry, rw);
            if (v >= Commands.V13) {
                ry = row(g, tr("Name", "Имя"), name, rx, ry, rw);
                ry = row(g, tr("Enchant", "Чары"), enchantments, rx, ry, rw);
            }
        } else if (which == Commands.EFFECT) {
            ry = row(g, tr("Seconds", "Секунды"), seconds, rx, ry, rw);
            ry = row(g, tr("Level", "Уровень"), level, rx, ry, rw);
            if (v >= Commands.V8) button(g, tr("Hide particles", "Без частиц"), rx + 52, ry, 90, hide, () -> hide = !hide);
        } else if (which == Commands.ENCHANT) {
            row(g, tr("Level", "Уровень"), level, rx, ry, rw);
        } else {
            double third = (rw - 52) / 3.0;
            g.text("x y z", rx, ry + 3, 0xD8D8D8, g.small);
            field(g, x, rx + 52, ry, third - 2, "~");
            field(g, y, rx + 52 + third, ry, third - 2, "~");
            field(g, z, rx + 52 + 2 * third, ry, third - 2, "~");
            ry += 16;
            if (which == Commands.PARTICLE) {
                ry = row(g, tr("Spread", "Разброс"), spread, rx, ry, rw);
                ry = row(g, tr("Count", "Кол-во"), amount, rx, ry, rw);
                row(g, tr("Speed", "Скорость"), speed, rx, ry, rw);
            } else if (which == Commands.SETBLOCK) {
                if (v < Commands.FLAT) row(g, tr("Data", "Данные"), data, rx, ry, rw);
            } else {
                ry = row(g, tr("Name", "Имя"), name, rx, ry, rw);
                int n = 0;
                for (int i = 0; i < FLAGS.length; i++) {
                    final String f = FLAGS[i];
                    if (!Commands.flag(f, v)) continue;
                    button(g, tr(FLAG_NAMES[i][0], FLAG_NAMES[i][1]), rx + n % 3 * (rw / 3), ry + n / 3 * 14, rw / 3 - 2, flags.contains(f), () -> {
                        if (!flags.remove(f)) flags.add(f);
                    });
                    n++;
                }
            }
        }
    }

    private int row(Ui g, String label, Editor e, int rx, int ry, int rw) {
        g.text(RecipesView.fit(g, label, 50), rx, ry + 3, 0xD8D8D8, g.small);
        field(g, e, rx + 52, ry, rw - 52, "");
        return ry + 16;
    }

    private void cloth(Ui g, double px, double py, double point) {
        g.rect(px - 1, py - 1, Banner.WIDTH * point + 2, Banner.HEIGHT * point + 2, 0);
        for (int cy = 0; cy < Banner.HEIGHT; cy++) for (int cx = 0; cx < Banner.WIDTH; cx++) {
            int c = Banner.RGB[banner.base];
            for (int[] q : banner.layers) {
                double a = Banner.cover(Banner.PATTERNS[q[0]][0], cx, cy);
                if (a <= 0) continue;
                int over = Banner.RGB[q[1]], mixed = 0;
                for (int s = 0; s <= 16; s += 8) mixed |= (int) Math.round((c >> s & 255) * (1 - a) + (over >> s & 255) * a) << s;
                c = mixed;
            }
            g.rect(px + cx * point, py + cy * point, point, point, c);
        }
    }

    private void banner(Ui g, int px, int py, int w, int h) {
        int v = item.version();
        if (layer >= banner.layers.size()) layer = banner.layers.size() - 1;
        List<String> patterns = new ArrayList<>();
        for (String[] p : Banner.PATTERNS) patterns.add(p[1].replace('_', ' '));
        list(g, px, py, 130, h, patterns, layer < 0 ? -1 : banner.layers.get(layer)[0], n -> {
            if (layer < 0 && banner.layers.size() < Banner.LAYERS) {
                banner.layers.add(new int[] {n, banner.base == 15 ? 0 : 15});
                layer = banner.layers.size() - 1;
            } else if (layer >= 0) {
                banner.layers.get(layer)[0] = n;
            }
        });
        int mx = px + 134;
        for (int i = 0; i <= Banner.LAYERS; i++) {
            final int n = i - 1;
            String label = n < 0 ? tr("Base", "Основа") : n < banner.layers.size() ? i + ". " + Banner.PATTERNS[banner.layers.get(n)[0]][1].replace('_', ' ') : i + ". -";
            button(g, label, mx + i % 2 * 70, py + i / 2 * 14, 68, layer == n && n < banner.layers.size(), n < banner.layers.size() ? () -> layer = n : null);
        }
        button(g, tr("+ Layer", "+ Слой"), mx, py + 56, 68, false, banner.layers.size() < Banner.LAYERS ? () -> {
            banner.layers.add(new int[] {0, banner.base == 15 ? 0 : 15});
            layer = banner.layers.size() - 1;
        } : null);
        button(g, tr("Remove", "Убрать"), mx + 70, py + 56, 68, false, layer >= 0 ? () -> {
            banner.layers.remove(layer);
            layer--;
        } : null);
        int chosen = layer < 0 ? banner.base : banner.layers.get(layer)[1];
        for (int i = 0; i < 16; i++) {
            final int n = i;
            double sx = mx + 144 + i % 4 * 13, sy = py + i / 4 * 13;
            g.rect(sx, sy, 12, 12, i == chosen ? 0xFFFFFF : 0);
            g.rect(sx + 1.5, sy + 1.5, 9, 9, Banner.RGB[i]);
            g.zone(sx, sy, 12, 12, () -> {
                if (layer < 0) banner.base = n;
                else banner.layers.get(layer)[1] = n;
            }, new String[][] {{Banner.COLORS[i].replace('_', ' '), "FFFFFF"}});
        }
        cloth(g, px + w - 42, py + 2, Math.max(1, Math.min(3, Math.floor((h - 4) / (double) Banner.HEIGHT))));
        if (v < Commands.COMPONENTS && item.game != null && item.inWorld) {
            boolean can = item.local || item.creative();
            button(g, tr("To inventory", "В инвентарь"), mx, py + 70, 138, false, can && !item.busy() ? () -> give(v) : null);
        }
    }

    /** Writes the banner into a free slot. */
    private void give(int v) {
        try {
            Map<String, Object> m = item.game.normal(banner.item(v));
            for (int i = 0; i < Slots.ARMOUR; i++) {
                if (item.game.get(i) != null) continue;
                item.run(Change.one(i, null, m), null);
                return;
            }
            item.say(BAD, tr("No free slot", "Нет свободного слота"));
        } catch (Exception e) {
            item.problem(e);
        }
    }
}
