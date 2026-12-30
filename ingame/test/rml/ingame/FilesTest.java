package rml.ingame;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardCopyOption;
import java.util.Arrays;

/** The disk side of the Files and Config sections, in a temporary folder only. */
final class FilesTest {
    private static int count;

    static void run() throws Exception {
        Path root = Files.createTempDirectory("rml-files-test").toRealPath();
        try {
            paths(root);
            listing(Files.createDirectory(root.resolve("list")));
            changes(Files.createDirectory(root.resolve("game")), Files.createDirectory(root.resolve("elsewhere")));
            text(Files.createDirectory(root.resolve("text")));
            syntax();
            editor();
        } finally {
            wipe(root);
        }
        System.out.println("files: " + count + " checks passed");
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
        count++;
    }

    private interface Body { void run() throws Exception; }

    private static void refused(Body b, String what) throws Exception {
        try {
            b.run();
        } catch (Disk.Refused e) {
            count++;
            return;
        }
        throw new AssertionError("not refused: " + what);
    }

    private static void wipe(Path p) throws IOException {
        if (Files.isDirectory(p, LinkOption.NOFOLLOW_LINKS)) {
            try (java.nio.file.DirectoryStream<Path> s = Files.newDirectoryStream(p)) {
                for (Path c : s) wipe(c);
            }
        }
        Files.delete(p);
    }

    private static void write(Path p, String t) throws IOException { Files.write(p, t.getBytes(StandardCharsets.UTF_8)); }

    private static String read(Path p) throws IOException { return new String(Files.readAllBytes(p), StandardCharsets.UTF_8); }

    private static void paths(Path root) throws Exception {
        Path spaced = Files.createDirectory(root.resolve("my game"));
        check(Disk.gameDir("Main --gameDir " + spaced + " --width 800", "/").equals(spaced), "gameDir with a space");
        check(Disk.gameDir("Main --gameDir " + spaced, "/").equals(spaced), "gameDir last");
        check(Disk.gameDir("Main", root.toString()).equals(root), "working directory");
        check(Disk.resolve(root, "/h", "a/../b").equals(root.resolve("b")), "relative");
        check(Disk.resolve(root, "/h", "~/x").equals(Paths.get("/h/x").toAbsolutePath()), "home");
        check(Disk.resolve(root, "/h", " /tmp ").equals(Paths.get("/tmp").toAbsolutePath()), "absolute");
        for (String bad : new String[] {"", " ", ".", "..", "a/b", "a\\b", "a:b", "a\nb"}) refused(() -> Disk.child(root, bad), "name " + bad);
        check(Disk.child(root, "ключ.yml").getFileName().toString().equals("ключ.yml"), "a Russian name");
    }

    private static void listing(Path dir) throws Exception {
        for (int i = 0; i < 30; i++) write(dir.resolve("f" + i), "x");
        Files.createDirectory(dir.resolve("zdir"));
        Disk.Listing l = Disk.list(dir, "", 100);
        check(!l.capped && l.entries.size() == 31 && l.entries.get(0).name.equals("zdir"), "folders first");
        l = Disk.list(dir, "", 10);
        check(l.capped && l.entries.size() == 10, "capped");
        check(Disk.list(dir, "F2", 100).entries.size() == 11, "filter");
    }

    private static void changes(Path game, Path out) throws Exception {
        Path a = game.resolve("a.txt");
        write(a, "A");
        write(game.resolve("b.txt"), "B");
        refused(() -> Disk.rename(a, "b.txt"), "rename over a file");
        check(read(game.resolve("b.txt")).equals("B"), "b untouched");
        Disk.Step r = Disk.rename(a, "c.txt");
        check(!Disk.exists(a) && read(game.resolve("c.txt")).equals("A"), "renamed");
        Disk.undo(game, r);
        check(read(a).equals("A"), "rename undone");

        refused(() -> Disk.copy(a, game.resolve("b.txt")), "copy over a file");
        Path tree = Files.createDirectory(game.resolve("tree"));
        write(out.resolve("secret"), "S");
        Files.createSymbolicLink(tree.resolve("to-out"), out);
        Files.createSymbolicLink(tree.resolve("broken"), out.resolve("none"));
        write(tree.resolve("in"), "I");
        Disk.Step c = Disk.copy(tree, game.resolve("tree2"));
        check(Files.isSymbolicLink(game.resolve("tree2/to-out")) && Files.isSymbolicLink(game.resolve("tree2/broken")), "links copied as links");
        check(read(game.resolve("tree2/in")).equals("I"), "copied");
        refused(() -> Disk.copy(tree, tree.resolve("inner")), "copy into itself");
        Disk.undo(game, c);
        check(!Disk.exists(game.resolve("tree2")) && read(out.resolve("secret")).equals("S"), "copy undone, target of links kept");

        Disk.Step d = Disk.trash(game, tree);
        check(!Disk.exists(tree) && d.now.startsWith(game.resolve(Disk.TRASH)), "in the trash");
        check(d.now.toString().endsWith(tree.toString().substring(1)), "the old path is kept: " + d.now);
        check(Files.isSymbolicLink(d.now.resolve("to-out")) && read(out.resolve("secret")).equals("S"), "links not followed");
        Disk.undo(game, d);
        check(read(tree.resolve("in")).equals("I"), "delete undone");

        Path link = Files.createSymbolicLink(game.resolve("link"), out);
        d = Disk.trash(game, link);
        check(!Disk.exists(link) && Files.isSymbolicLink(d.now) && read(out.resolve("secret")).equals("S"), "only the link is deleted");
        Disk.undo(game, d);
        check(Files.isSymbolicLink(link), "link back");

        d = Disk.trash(game, a);
        write(a, "new");
        final Disk.Step back = d;
        refused(() -> Disk.undo(game, back), "undo over a new file");
        check(read(a).equals("new") && read(d.now).equals("A"), "both kept");
        Disk.Step again = Disk.trash(game, a);
        check(!again.now.equals(d.now), "two of one name in the trash");
        refused(() -> Disk.trash(game, game), "the game folder");
        refused(() -> Disk.trash(game, game.getParent()), "its parent");
        Disk.Step t = Disk.trash(game, game.resolve(Disk.TRASH).resolve(game.resolve(Disk.TRASH).toFile().list()[0]));
        check(Disk.exists(t.now), "deleting inside the trash only moves");

        Disk.Step f = Disk.folder(game, "new");
        check(Files.isDirectory(f.now), "folder");
        refused(() -> Disk.folder(game, "new"), "folder twice");
        Disk.undo(game, f);
        check(!Disk.exists(f.now), "folder undone");
    }

    private static TextFile round(Path p, byte[] bytes) throws IOException {
        Files.write(p, bytes);
        TextFile f = TextFile.load(p);
        if (!f.readOnly()) {
            f.save(f.text);
            check(Arrays.equals(Files.readAllBytes(p), bytes), "same bytes after a save: " + p.getFileName() + " " + f.charset);
        }
        return f;
    }

    private static void text(Path dir) throws Exception {
        TextFile f = round(dir.resolve("lf"), "a\nb\n".getBytes(StandardCharsets.UTF_8));
        check(f.eol.equals("\n") && f.text.equals("a\nb\n"), "lf");
        f = round(dir.resolve("crlf"), "a\r\nb: ж\r\n".getBytes(StandardCharsets.UTF_8));
        check(f.eol.equals("\r\n") && f.text.equals("a\nb: ж\n"), "crlf");
        check(round(dir.resolve("cr"), "a\rb\r".getBytes(StandardCharsets.UTF_8)).eol.equals("\r"), "cr");
        check(round(dir.resolve("mixed"), "a\r\nb\nc\r".getBytes(StandardCharsets.UTF_8)).text.equals("a\r\nb\nc\r"), "mixed kept");
        check(round(dir.resolve("bom"), "\uFEFFa\r\n".getBytes(StandardCharsets.UTF_8)).bom, "bom");
        check(round(dir.resolve("u16"), "\uFEFFжук\r\n".getBytes(StandardCharsets.UTF_16LE)).text.equals("жук\n"), "utf-16");
        f = round(dir.resolve("latin"), new byte[] {'a', (byte) 0xE9, '\n'});
        check(f.charset == StandardCharsets.ISO_8859_1, "latin-1 fallback");
        final TextFile latin = f;
        refused(() -> latin.save("ж"), "letters outside the encoding");
        check(round(dir.resolve("bin"), new byte[] {1, 0, 2}).binary, "binary");
        byte[] big = new byte[TextFile.LIMIT + 10];
        Arrays.fill(big, (byte) 'a');
        f = round(dir.resolve("big"), big);
        check(f.cut && f.readOnly() && f.text.length() == TextFile.LIMIT, "big is read only");

        Path p = dir.resolve("conf.yml");
        write(p, "a: 1\n");
        Files.setPosixFilePermissions(p, java.nio.file.attribute.PosixFilePermissions.fromString("rw-r-----"));
        f = TextFile.load(p);
        f.save("a: 2\n");
        check(read(p).equals("a: 2\n") && read(dir.resolve("conf.yml.rml-bak")).equals("a: 1\n"), "saved with a backup");
        check(java.nio.file.attribute.PosixFilePermissions.toString(Files.getPosixFilePermissions(p)).equals("rw-r-----"), "permissions kept");
        f.save("a: 3\n");
        check(read(dir.resolve("conf.yml.rml-bak")).equals("a: 2\n"), "one backup");
        write(p, "a: 9\n");
        final TextFile stale = f;
        check(stale.changedOnDisk(), "change seen");
        refused(() -> stale.save("a: 4\n"), "changed on disk");
        check(read(p).equals("a: 9\n"), "not overwritten");
        Files.delete(p);
        refused(() -> stale.save("a: 4\n"), "deleted on disk");
        for (String n : dir.toFile().list()) check(!n.endsWith(".tmp"), "no temporary files left: " + n);

        write(dir.resolve("real"), "x\n");
        Files.createSymbolicLink(dir.resolve("ln"), dir.resolve("real"));
        TextFile.load(dir.resolve("ln")).save("y\n");
        check(Files.isSymbolicLink(dir.resolve("ln")) && read(dir.resolve("real")).equals("y\n"), "a link stays a link");
    }

    private static void good(int lang, String t) {
        Syntax.Problem p = Syntax.check(lang, t, null);
        check(p == null, "valid: " + t + (p == null ? "" : " -> line " + p.line + " " + p.en));
    }

    private static void bad(int lang, String t, int line) {
        Syntax.Problem p = Syntax.check(lang, t, null);
        check(p != null && p.line == line, "invalid at " + line + ": " + t + " -> " + (p == null ? "passed" : p.line + " " + p.en));
    }

    private static void syntax() {
        good(Syntax.JSON, "{\"a\": [1, -2.5e3, true, null, \"x\\n\\u0041\"], \"b\": {}}");
        bad(Syntax.JSON, "{\n\"a\": 1,\n}", 2);
        bad(Syntax.JSON, "{\"a\": 01}", 0);
        bad(Syntax.JSON, "{}\n}", 1);
        bad(Syntax.JSON, "[1,\nNaN]", 1);
        bad(Syntax.JSON, "[\"a\n]", 0);
        good(Syntax.YAML, "# c\na: 1\nb:\n  c: 'it''s # not a comment'\n  d: [1, 2,\n    3]\n  e: |\n    free: [ text\n    \t x\n  f:\n  - g: 1\n    h: 2\n  - g: 3\n- z\n");
        good(Syntax.YAML, "list:\n- a\n- b\nx: \"two\n  lines\"\ny: a long plain\n  value\nurl: http://x/y#z\nk: don't\n");
        good(Syntax.YAML, "a: &x\n  b: 1\nc:\n  <<: *x\n");
        bad(Syntax.YAML, "a: 1\n\tb: 2", 1);
        bad(Syntax.YAML, "a: 'x\nb: 2\n", 0);
        bad(Syntax.YAML, "a: 1\na: 2\n", 1);
        bad(Syntax.YAML, "a:\n    b: 1\n  c: 2\n", 2);
        bad(Syntax.YAML, "a: 1\nbroken\n", 1);
        bad(Syntax.YAML, "a: [1, 2\n", 0);
        check(Syntax.check(Syntax.YAML, "a: yes please\n", "a: 5\n") != null, "a number became text");
        check(Syntax.check(Syntax.YAML, "a: 6\nb: x\n", "a: 5\nb: y\n") == null, "same types");
        good(Syntax.PROPERTIES, "# c\nmotd=A \\u00a7 server\nkey_key.attack:-100\nlong=a \\\n  b\n");
        bad(Syntax.PROPERTIES, "a=1\na=2\n", 1);
        bad(Syntax.PROPERTIES, "a=\\u12\n", 0);
        check(Syntax.colors(Syntax.YAML, "a: true # x")[0] == Syntax.KEY, "key colour");
        check(Syntax.colors(Syntax.JSON, " \"a\": \"b\"").length == 9, "colours cover the line");
        for (String odd : new String[] {"", "\"", "'", "\"\\", "- ", ":", "a:", "#", "[", "}"}) {
            for (int l = 0; l <= 3; l++) {
                Syntax.colors(l, odd);
                Syntax.check(l, odd, odd);
            }
        }
    }

    private static void editor() {
        CodeArea a = new CodeArea(Syntax.YAML, "a:\n  b: 1\n");
        a.show(1);
        a.key(Keys.END, false, false, null);
        a.key(Keys.ENTER, false, false, null);
        for (int c : "c: 2".toCharArray()) a.type(c);
        check(a.text().equals("a:\n  b: 1\n  c: 2\n"), "typed with indent: " + a.text());
        a.undo();
        check(a.text().equals("a:\n  b: 1\n  \n"), "typing is one step: " + a.text());
        a.undo();
        check(a.text().equals("a:\n  b: 1\n"), "undone");
        a.redo();
        a.redo();
        check(a.text().equals("a:\n  b: 1\n  c: 2\n"), "redone");
        a.key(Keys.A, true, false, null);
        a.key(Keys.BACKSPACE, false, false, null);
        check(a.text().isEmpty(), "all deleted");
        a.undo();
        a.find = "C:";
        a.seek(false, true);
        check(a.line() == 2 && a.position().equals("1/1"), "found " + a.position());
        a.locked = true;
        check(!a.type('x') && !a.canUndo(), "read only");
    }
}
