package rml.ingame;

import java.net.URL;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The running version as one number, major*10000 + minor*100 + patch; 0 is anything before 1.0, -1 unknown. */
final class Version {
    private static volatile int found = -2;

    private Version() {}

    static int of(int major, int minor, int patch) { return major * 10000 + minor * 100 + patch; }

    /** "1.12.2", "b1.7.3", "1.20.4-forge", "26.4.1"; -1 for anything else. */
    static int parse(String s) {
        if (s == null) return -1;
        if (s.matches("(?i)(rd-|inf-|[abc]\\d).*")) return 0;
        Matcher m = Pattern.compile("(\\d{1,2})\\.(\\d{1,2})(?:\\.(\\d{1,2}))?(?:[-+ _].*)?").matcher(s);
        return m.matches() ? of(Integer.parseInt(m.group(1)), Integer.parseInt(m.group(2)), m.group(3) == null ? 0 : Integer.parseInt(m.group(3))) : -1;
    }

    /** From the launch arguments and the paths of the game's archive. */
    static int guess(String command, String classPath, String separator) {
        if (command != null) {
            Matcher m = Pattern.compile("--version (\\S+)").matcher(command);
            if (m.find() && parse(m.group(1)) >= 0) return parse(m.group(1));
        }
        for (String p : classPath.split(Pattern.quote(separator))) {
            if (!p.endsWith(".jar") || p.contains("/lib/") || p.contains("/libraries/")) continue;
            String[] part = p.replace('\\', '/').split("/");
            String name = part[part.length - 1];
            int v = parse(name.substring(0, name.length() - 4));
            if (v < 0 && part.length > 2 && part[part.length - 3].equals("versions")) v = parse(part[part.length - 2]);
            if (v >= 0) return v;
        }
        return -1;
    }

    /** What the game says of itself (1.14 and later), else what its launch tells. Looked for once. */
    static int running() {
        if (found != -2) return found;
        int v = -1;
        try {
            URL u = Live.loader() == null ? null : Live.loader().getResource("version.json");
            String json = u == null ? null : Art.text("version.json");
            if (json != null) v = parse(String.valueOf(Json.get(Json.parse(json), "id")));
        } catch (Exception e) {
            // Told by the launch instead.
        }
        if (v < 0) v = guess(System.getProperty("sun.java.command"), System.getProperty("java.class.path", ""), java.io.File.pathSeparator);
        Hooks.debug("version " + v);
        return found = v;
    }
}
