package rml.ingame;

import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.FileTime;
import java.io.IOException;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.stream.Stream;

/** Named places, kept per world or server. */
final class Points {
    private Points() {}

    /** The world being played is the one whose lock the game touched last. */
    static String world(Path game) {
        Path best = null;
        FileTime when = null;
        try (Stream<Path> saves = Files.list(game.resolve("saves"))) {
            for (Path p : (Iterable<Path>) saves::iterator) {
                Path lock = p.resolve("session.lock");
                if (!Files.isRegularFile(lock)) continue;
                FileTime t = Files.getLastModifiedTime(lock);
                if (when == null || t.compareTo(when) > 0) {
                    when = t;
                    best = p;
                }
            }
        } catch (IOException e) {
            // No list of worlds: one set of points for all.
        }
        return "world:" + (best == null ? "" : best.getFileName().toString());
    }

    static Map<String, Object> make(String place, String name, double[] at) {
        return Banner.map("place", place, "name", name, "x", round(at[0]), "y", round(at[1]), "z", round(at[2]));
    }

    private static String round(double d) { return String.format(Locale.ROOT, "%.1f", d); }

    static String where(Map<String, Object> p) { return p.get("x") + " " + p.get("y") + " " + p.get("z"); }

    /** The indexes of a place's points. */
    static List<Integer> of(List<Map<String, Object>> all, String place) {
        List<Integer> l = new java.util.ArrayList<>();
        for (int i = 0; i < all.size(); i++) if (place.equals(all.get(i).get("place"))) l.add(i);
        return l;
    }

    /** The teleport without its slash; null before 1.3. */
    static String teleport(int v, String name, Map<String, Object> p) {
        return v < Commands.V13 ? null : "tp " + Commands.self(v, name) + " " + where(p);
    }
}
