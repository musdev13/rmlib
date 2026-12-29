package rml.ingame;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Arrays;

/** One server as the menu uses it, and the files of it that are open in the editor. Not for the game's thread. */
final class Remote {
    private static final int OPEN_LIMIT = 4 << 20;

    final Sftp.Host host;
    private volatile Sftp current;

    Remote(Sftp.Host host) { this.host = host; }

    /** The connection, made anew if the last one ended. */
    synchronized Sftp get() throws IOException {
        Sftp s = current;
        if (s != null && !s.dead()) return s;
        s = Sftp.connect(host);
        current = s;
        s.start();
        return s;
    }

    boolean connected() {
        Sftp s = current;
        return s != null && !s.dead();
    }

    /** From any thread: ends the connection, and what waits for it fails. */
    void cancel() {
        Sftp s = current;
        if (s != null) s.cancel();
    }

    /** A server's file open in the editor, which works on a copy of it in the menu's folder. */
    static final class Link {
        final Remote remote;
        final String path;
        final Path local;
        /** What the server had when we last read or wrote it. */
        private byte[] base;

        Link(Remote remote, String path, Path game) {
            this.remote = remote;
            this.path = path;
            String key = remote.host.user + "@" + remote.host.host + ":" + remote.host.port + path;
            String folder = java.util.UUID.nameUUIDFromBytes(key.getBytes(StandardCharsets.UTF_8)).toString().substring(0, 13);
            String name = Sftp.last(path).replaceAll("[\\\\/:*?\"<>|\\x00-\\x1f]", "_");
            local = game.resolve(".rml-menu").resolve("sftp").resolve(folder).resolve(name);
        }

        String label() { return Sftp.last(path) + "  (sftp " + remote.host.name + ": " + Sftp.parent(path) + ")"; }

        /** Reads the file from the server into the copy. */
        void fetch() throws IOException {
            byte[] b = remote.get().read(path, OPEN_LIMIT);
            Files.createDirectories(local.getParent());
            Path tmp = Files.createTempFile(local.getParent(), ".rml-", ".tmp");
            try {
                Files.write(tmp, b);
                Files.move(tmp, local, StandardCopyOption.REPLACE_EXISTING);
            } finally {
                Files.deleteIfExists(tmp);
            }
            base = b;
        }

        /** Saves the copy and then the server's file; refuses if that one changed meanwhile. */
        void save(TextFile file, String text) throws IOException {
            Sftp s = remote.get();
            if (!Arrays.equals(s.read(path, OPEN_LIMIT), base)) throw new Disk.Refused("The file changed on the server since it was opened", "Файл на сервере изменился после открытия");
            byte[] next = file.encode(text);
            file.save(text);
            s.put(path, new java.io.ByteArrayInputStream(next), true);
            base = next;
        }
    }

    /** Counts what goes into a file, for the busy line. */
    static final class Count extends java.io.FilterOutputStream {
        volatile long n;

        Count(OutputStream to) { super(to); }

        @Override public void write(byte[] b, int from, int len) throws IOException {
            out.write(b, from, len);
            n += len;
        }
    }

    /** Downloads into a folder under the same name; never over anything. */
    Path download(String path, Path folder, java.util.concurrent.atomic.AtomicReference<Count> progress) throws IOException {
        Path to = Disk.child(folder, Sftp.last(path));
        String name = Sftp.last(path);
        Disk.Refused taken = new Disk.Refused(name + " already exists in the local folder", name + " уже есть в локальной папке");
        if (Disk.exists(to)) throw taken;
        Path tmp = Files.createTempFile(folder, ".rml-", ".tmp");
        try {
            try (Count c = new Count(Files.newOutputStream(tmp))) {
                progress.set(c);
                get().read(path, c, Long.MAX_VALUE);
            }
            try {
                Files.move(tmp, to);
            } catch (java.nio.file.FileAlreadyExistsException e) {
                throw taken;
            }
        } finally {
            Files.deleteIfExists(tmp);
        }
        return to;
    }
}
