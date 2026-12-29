package rml.ingame;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.concurrent.atomic.AtomicReference;

/**
 * The protocol against canned bytes always; against a real server when the system property rml.test.sftp names a
 * host that can be reached with the options of rml.ingame.sshOptions (rml.test.port, rml.test.dir: an empty folder
 * on it, which must be this machine).
 */
final class SftpTest {
    private static int passed, failed;

    static int[] run() throws Exception {
        arguments();
        messages();
        canned();
        if (System.getProperty("rml.test.sftp") != null) real();
        return new int[] {passed, failed};
    }

    private static void check(boolean ok, String what) {
        if (ok) passed++;
        else {
            failed++;
            System.out.println("FAIL sftp " + what);
        }
    }

    private interface Body { void run() throws Exception; }

    private static void refused(Body b, String part, String what) throws Exception {
        try {
            b.run();
            check(false, what + ": nothing was refused");
        } catch (IOException e) {
            check(String.valueOf(e.getMessage()).contains(part), what + ": " + e.getMessage());
        }
    }

    private static void arguments() throws Exception {
        for (String bad : new String[] {"", "-oProxyCommand=x", "a b", "a\nb"}) refused(() -> Sftp.Host.of("", bad, "", "", ""), "host", "host " + bad);
        refused(() -> Sftp.Host.of("", "h", "", "-l", ""), "user", "user option");
        for (String bad : new String[] {"0", "65536", "x"}) refused(() -> Sftp.Host.of("", "h", bad, "", ""), "port", "port " + bad);
        Sftp.Host h = Sftp.Host.of("", " box ", "2222", "me", "");
        check(h.name.equals("me@box"), "default name");
        List<String> c = h.command("-F /tmp/c");
        check(c.get(0).equals("ssh") && c.subList(c.size() - 4, c.size()).toString().equals("[-s, --, box, sftp]"), "order: " + c);
        check(c.contains("BatchMode=yes") && c.contains("StrictHostKeyChecking=yes") && c.indexOf("StrictHostKeyChecking=yes") < c.indexOf("-F"), "options: " + c);
        check(c.contains("2222") && c.contains("me") && !Sftp.Host.of("", "box", "", "", "").command(null).contains("-p"), "port and user");
    }

    private static void messages() {
        check(Sftp.explain("No ED25519 host key is known for x\nHost key verification failed.").en.startsWith("Unknown server key"), "unknown key");
        check(Sftp.explain("REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed.").en.contains("CHANGED"), "changed key");
        check(Sftp.explain("me@x: Permission denied (publickey,password).").en.contains("Passwords are not supported"), "password");
        check(Sftp.explain("").en.equals("Connection lost"), "silence");
    }

    private static byte[] packet(int type, Object... parts) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        DataOutputStream d = new DataOutputStream(b);
        d.writeByte(type);
        for (Object p : parts) {
            if (p instanceof Integer) d.writeInt((Integer) p);
            else {
                byte[] s = ((String) p).getBytes(StandardCharsets.UTF_8);
                d.writeInt(s.length);
                d.write(s);
            }
        }
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        new DataOutputStream(all).writeInt(b.size());
        b.writeTo(all);
        return all.toByteArray();
    }

    private static Sftp over(byte[]... replies) throws IOException {
        ByteArrayOutputStream in = new ByteArrayOutputStream();
        for (byte[] r : replies) in.write(r);
        return new Sftp(new ByteArrayInputStream(in.toByteArray()), new ByteArrayOutputStream(), null, 5000);
    }

    private static void canned() throws Exception {
        Sftp s = over(packet(2, 3), packet(104, 1, 1, "/home/me", "long", 0), packet(101, 2, 2, "no", ""));
        s.start();
        check(s.real(".").equals("/home/me"), "realpath");
        check(s.stat("/gone", false) == null, "missing");
        // A folder of three names, one of which would lead out of it.
        Sftp l = over(packet(2, 3), packet(102, 1, "h"), packet(104, 2, 3, "../x", "", 0, "b.txt", "", 4, 0100644, "a", "", 4, 040755), packet(101, 3, 1, "eof", ""), packet(101, 4, 0, "ok", ""));
        l.start();
        Disk.Listing list = l.list("/d", 10);
        check(list.entries.size() == 2 && list.entries.get(0).name.equals("a") && list.entries.get(0).dir && list.entries.get(1).file, "listing");
        Sftp cut = over(packet(2, 3), new byte[] {0, 0, 0, 9, 104});
        cut.start();
        refused(() -> cut.real("."), "Connection lost", "cut off");
        check(cut.dead(), "dead after that");
        Sftp huge = over(new byte[] {127, 0, 0, 0, 2});
        refused(huge::start, "Connection lost", "huge packet");
    }

    private static void real() throws Exception {
        String dir = System.getProperty("rml.test.dir");
        Sftp.Host h = Sftp.Host.of("t", System.getProperty("rml.test.sftp"), System.getProperty("rml.test.port"), "", "");
        Remote r = new Remote(h);
        Sftp s = r.get();
        Path root = new File(dir).toPath();
        check(s.real(dir).equals(dir), "real folder");
        s.mkdir(dir + "/sub");
        check(Files.isDirectory(root.resolve("sub")), "mkdir");
        refused(() -> s.mkdir(dir + "/sub"), "exists", "mkdir twice");
        byte[] big = new byte[200000];
        new java.util.Random(1).nextBytes(big);
        s.put(dir + "/big", new ByteArrayInputStream(big), false);
        check(java.util.Arrays.equals(Files.readAllBytes(root.resolve("big")), big), "upload");
        check(java.util.Arrays.equals(s.read(dir + "/big", 1 << 20), big), "read");
        refused(() -> s.read(dir + "/big", 1000), "too big", "cap");
        refused(() -> s.put(dir + "/big", new ByteArrayInputStream(new byte[1]), false), "exists", "no overwrite");
        Path f = root.resolve("f.yml");
        Files.write(f, "a: 1\r\n".getBytes(StandardCharsets.UTF_8));
        Files.setPosixFilePermissions(f, java.nio.file.attribute.PosixFilePermissions.fromString("rw-rw-rw-"));
        Files.createSymbolicLink(root.resolve("ln"), f);
        s.put(dir + "/ln", new ByteArrayInputStream("a: 2".getBytes(StandardCharsets.UTF_8)), true);
        check(Files.isSymbolicLink(root.resolve("ln")) && new String(Files.readAllBytes(f)).equals("a: 2"), "a link is written through");
        check(java.nio.file.attribute.PosixFilePermissions.toString(Files.getPosixFilePermissions(f)).equals("rw-rw-rw-"), "permissions kept");
        Disk.Listing l = s.list(dir, 100);
        check(l.entries.size() == 4 && l.entries.get(0).name.equals("sub"), "list " + l.entries.size());
        check(s.list(dir, 2).capped, "capped");

        Path game = Files.createTempDirectory("rml-sftp-game"), down = Files.createTempDirectory("rml-sftp-down");
        r.download(dir + "/big", down, new AtomicReference<>());
        check(java.util.Arrays.equals(Files.readAllBytes(down.resolve("big")), big), "download");
        refused(() -> r.download(dir + "/big", down, new AtomicReference<>()), "already exists", "download twice");

        Files.write(f, "a: 1\r\n".getBytes(StandardCharsets.UTF_8));
        Remote.Link link = new Remote.Link(r, dir + "/f.yml", game);
        link.fetch();
        TextFile t = TextFile.load(link.local);
        link.save(t, "a: 3\n");
        check(new String(Files.readAllBytes(f)).equals("a: 3\r\n"), "save keeps line endings");
        Files.write(f, "other".getBytes(StandardCharsets.UTF_8));
        refused(() -> link.save(t, "a: 4\n"), "changed on the server", "conflict");
        check(new String(Files.readAllBytes(f)).equals("other"), "conflict leaves it");

        s.rename(dir + "/big", dir + "/sub/big2");
        refused(() -> s.rename(dir + "/f.yml", dir + "/sub/big2"), "exists", "rename over");
        refused(() -> s.delete(dir + "/sub"), "only empty", "folder with things");
        s.delete(dir + "/sub/big2");
        s.delete(dir + "/sub");
        check(!Files.exists(root.resolve("sub")), "delete");
        for (String n : root.toFile().list()) check(!n.startsWith(".rml-"), "temporary left: " + n);

        r.cancel();
        refused(() -> s.real("."), "Connection lost", "after cancel");
        check(r.get() != s && r.get().real(dir).equals(dir), "connects again");
        r.cancel();
        refused(() -> new Remote(Sftp.Host.of("", "localhost", System.getProperty("rml.test.port"), "", "")).get(), "Unknown server key", "unknown host key");
    }
}
