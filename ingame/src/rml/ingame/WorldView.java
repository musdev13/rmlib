package rml.ingame;

/** Time, weather, game mode and difficulty, by commands; before 1.3 the clock of an own world is set directly. */
final class WorldView extends Page {
    private final Probe.Clock clock = new Probe.Clock();

    WorldView(Ui ui, ItemView item, RecipesView recipes) { super(ui, item, recipes); }

    /** An own world of a version without commands. */
    private boolean bare() {
        try {
            return item.inWorld && item.local && item.version() < Commands.V13;
        } catch (RuntimeException e) {
            return false;
        }
    }

    @Override boolean available() {
        if (item.game == null || item.version() < 0) return false;
        if (item.version() >= Commands.V13) return true;
        if (!bare()) return item.inWorld || Boolean.TRUE.equals(clock.found);
        look();
        return Boolean.TRUE.equals(clock.found);
    }

    private void look() {
        try {
            clock.look(item.game.game());
        } catch (Exception e) {
            clock.found = Boolean.FALSE;
        }
    }

    @Override void draw(Ui g, int x, int y, int w, int h) {
        if (!item.tick(g, x, y, w, h)) return;
        int v = item.version(), ty = y + 4;
        String group = null, why = null;
        int column = 0;
        for (String[] c : Commands.world(v, bare())) {
            if (!c[0].equals(group)) {
                if (group != null) ty += 26;
                group = c[0];
                column = 0;
                g.text(tr(c[4], c[5]), x + 4, ty, 0xFFFF55, g.small);
            }
            final String line = c[1];
            Runnable click;
            if (bare()) {
                click = () -> time(Long.parseLong(line.substring(line.lastIndexOf(' ') + 1)));
            } else {
                String no = item.blocked(line.split(" ")[0]);
                if (no != null) why = no;
                click = no != null ? null : () -> item.order(line);
            }
            button(g, tr(c[2], c[3]), x + 4 + column++ * (w / 4.0), ty + 10, w / 4.0 - 6, false, click);
        }
        status(g, x, y + h - 12, w, why != null ? why : bare() ? tr("This version has no commands: the time is set in the world", "В этой версии нет команд: время меняется прямо в мире") : null,
                why != null ? BAD : PLAIN);
    }

    private void time(long ofDay) {
        try {
            clock.set(ofDay);
            item.say(GOOD, tr("Time set", "Время изменено"));
        } catch (Exception e) {
            item.problem(e);
        }
    }
}
