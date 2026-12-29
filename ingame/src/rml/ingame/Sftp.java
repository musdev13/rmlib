package rml.ingame;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * SFTP version 3 over the standard streams of the system's OpenSSH client, so that the player's keys, agent, ssh
 * config and known_hosts apply. Passwords are not supported. One request is in flight at a time; a watchdog ends a
 * connection that stays silent.
 */
final class Sftp {
    private static final int INIT = 1, VERSION = 2, OPEN = 3, CLOSE = 4, READ = 5, WRITE = 6, LSTAT = 7, FSETSTAT = 10,
            OPENDIR = 11, READDIR = 12, REMOVE = 13, MKDIR = 14, RMDIR = 15, REALPATH = 16, STAT = 17, RENAME = 18,
            STATUS = 101, HANDLE = 102, DATA = 103, NAME = 104, ATTRS = 105, EXTENDED = 200;
    private static final int EOF = 1, NO_SUCH_FILE = 2, DENIED = 3;
    private static final int F_READ = 1, F_WRITE = 2, F_CREAT = 8, F_TRUNC = 0x10, F_EXCL = 0x20;
    private static final int CHUNK = 32768, PACKET = 1 << 18;
    /** Extra options for ssh, split at spaces; for tests only. */
    static final String OPTIONS = "rml.ingame.sshOptions";

    static final class Attrs {
        long size, time;
        /** -1 if the server did not say. */
        int mode = -1;

        boolean dir() { return mode >= 0 && (mode & 0170000) == 0040000; }
        boolean link() { return mode >= 0 && (mode & 0170000) == 0120000; }
        boolean file() { return mode >= 0 && (mode & 0170000) == 0100000; }
    }

    /** A saved connection; nothing secret is in it. */
    static final class Host {
        final String name, host, user, start;
        final int port;

        Host(String name, String host, int port, String user, String start) {
            this.name = name;
            this.host = host;
            this.port = port;
            this.user = user;
            this.start = start;
        }

        /** Checks what was typed; a value must never be read by ssh as an option. */
        static Host of(String name, String host, String port, String user, String start) throws Disk.Refused {
            host = host.trim();
            user = user.trim();
            port = port.trim();
            if (host.isEmpty()) throw new Disk.Refused("The host is empty", "Не указан сервер");
            if (!word(host)) throw new Disk.Refused("The host has a forbidden character", "В адресе сервера запрещённый символ");
            if (!user.isEmpty() && !word(user)) throw new Disk.Refused("The user name has a forbidden character", "В имени пользователя запрещённый символ");
            int p = 0;
            if (!port.isEmpty()) {
                try {
                    p = Integer.parseInt(port);
                } catch (NumberFormatException e) {
                    p = -1;
                }
                if (p < 1 || p > 65535) throw new Disk.Refused("The port is from 1 to 65535", "Порт — от 1 до 65535");
            }
            name = name.trim().isEmpty() ? (user.isEmpty() ? host : user + "@" + host) : name.trim();
            return new Host(name, host, p, user, start.trim());
        }

        private static boolean word(String s) {
            if (s.startsWith("-")) return false;
            for (int i = 0; i < s.length(); i++) if (s.charAt(i) <= ' ' || s.charAt(i) == 127) return false;
            return true;
        }

        /** The whole command: a list, never a shell. */
        List<String> command(String extra) {
            List<String> c = new ArrayList<>();
            c.add("ssh");
            // The first value of an option wins, so these hold whatever the config says.
            for (String o : new String[] {"BatchMode=yes", "StrictHostKeyChecking=yes", "ConnectTimeout=10", "ServerAliveInterval=5",
                    "ServerAliveCountMax=3", "ForwardAgent=no", "ForwardX11=no", "ClearAllForwardings=yes", "PermitLocalCommand=no"}) {
                c.add("-o");
                c.add(o);
            }
            if (extra != null) for (String o : extra.split(" ")) if (!o.isEmpty()) c.add(o);
            if (port > 0) {
                c.add("-p");
                c.add(Integer.toString(port));
            }
            if (!user.isEmpty()) {
                c.add("-l");
                c.add(user);
            }
            c.add("-T");
            c.add("-s");
            c.add("--");
            c.add(host);
            c.add("sftp");
            return c;
        }
    }

    private static final Set<Process> running = ConcurrentHashMap.newKeySet();
    private static boolean hooked;

    private final DataInputStream in;
    private final DataOutputStream out;
    private final Process process;
    private final StringBuilder errors = new StringBuilder();
    private Thread errorReader;
    private int id;
    private boolean posixRename;
    private volatile boolean dead, cancelled, timedOut;
    /** When the request in flight has to be answered; 0 if there is none. */
    private volatile long deadline;
    private final int patience;

    /** Over any two streams; {@link #start} greets the server. */
    Sftp(InputStream in, OutputStream out, Process process, int patience) {
        this.in = new DataInputStream(new java.io.BufferedInputStream(in, 1 << 16));
        this.out = new DataOutputStream(new java.io.BufferedOutputStream(out, 1 << 16));
        this.process = process;
        this.patience = patience;
    }

    /** Runs ssh; the greeting happens with {@link #start}. */
    static Sftp connect(Host h) throws IOException {
        Process p;
        try {
            p = new ProcessBuilder(h.command(System.getProperty(OPTIONS))).start();
        } catch (IOException e) {
            throw new Disk.Refused("No ssh program: install the OpenSSH client", "Нет программы ssh: установите клиент OpenSSH");
        }
        synchronized (running) {
            if (!hooked) Runtime.getRuntime().addShutdownHook(new Thread(() -> {
                for (Process q : running) q.destroy();
            }, "rml-ingame ssh"));
            hooked = true;
        }
        running.add(p);
        Sftp s = new Sftp(p.getInputStream(), p.getOutputStream(), p, 30000);
        s.drain(p.getErrorStream());
        s.watch();
        return s;
    }

    private void drain(InputStream err) {
        errorReader = daemon(() -> {
            try {
                byte[] b = new byte[512];
                for (int n; (n = err.read(b)) >= 0; ) {
                    synchronized (errors) {
                        errors.append(new String(b, 0, n, StandardCharsets.UTF_8));
                        if (errors.length() > 4096) errors.delete(0, errors.length() - 4096);
                    }
                }
            } catch (IOException closed) {
                // The process is gone.
            }
        }, "rml-ingame ssh errors");
    }

    private void watch() {
        daemon(() -> {
            while (!dead) {
                long d = deadline;
                if (d != 0 && System.currentTimeMillis() > d) {
                    timedOut = true;
                    end();
                }
                try {
                    Thread.sleep(250);
                } catch (InterruptedException e) {
                    return;
                }
            }
        }, "rml-ingame ssh watch");
    }

    private static Thread daemon(Runnable r, String name) {
        Thread t = new Thread(r, name);
        t.setDaemon(true);
        t.start();
        return t;
    }

    boolean dead() { return dead || process != null && !process.isAlive(); }

    /** Ends the connection from any thread; a request in flight fails. */
    void cancel() {
        cancelled = true;
        end();
    }

    private void end() {
        dead = true;
        if (process != null) {
            process.destroy();
            running.remove(process);
        }
    }

    synchronized void start() throws IOException {
        try {
            arm();
            out.writeInt(5);
            out.writeByte(INIT);
            out.writeInt(3);
            out.flush();
            Reply r = receive();
            if (r.type != VERSION) throw new IOException("not an SFTP server");
            r.number();
            while (r.left() > 0) {
                String name = r.text();
                r.bytes();
                if (name.equals("posix-rename@openssh.com")) posixRename = true;
            }
            deadline = 0;
        } catch (IOException e) {
            throw broken(e);
        }
    }

    private void arm() { deadline = System.currentTimeMillis() + patience; }

    /** A failure of the connection itself, in words; the connection is over. */
    private Disk.Refused broken(IOException e) {
        deadline = 0;
        if (errorReader != null) {
            try {
                errorReader.join(1000);
            } catch (InterruptedException i) {
                Thread.currentThread().interrupt();
            }
        }
        end();
        String said;
        synchronized (errors) {
            said = errors.toString();
        }
        Hooks.debug("sftp: " + e + " " + said.trim());
        if (cancelled) return new Disk.Refused("Cancelled", "Отменено");
        if (timedOut) return new Disk.Refused("The server did not answer in time", "Сервер не ответил вовремя");
        return explain(said);
    }

    static Disk.Refused explain(String said) {
        if (said.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")) return new Disk.Refused("The server's key has CHANGED, not connecting. Check it in a terminal", "Ключ сервера ИЗМЕНИЛСЯ, не подключаюсь. Проверьте в терминале");
        if (said.contains("Host key verification failed") || said.contains("host key is known")) return new Disk.Refused("Unknown server key: connect once with ssh in a terminal and check it", "Ключ сервера неизвестен: один раз подключитесь через ssh в терминале и проверьте его");
        if (said.contains("Permission denied (")) return new Disk.Refused("Login refused. Passwords are not supported: use a key or ssh-agent", "Вход отклонён. Пароли не поддерживаются: нужен ключ или ssh-agent");
        if (said.contains("Could not resolve hostname")) return new Disk.Refused("No such host", "Сервер с таким именем не найден");
        if (said.contains("Connection refused")) return new Disk.Refused("Connection refused: check the host and port", "Соединение отклонено: проверьте адрес и порт");
        if (said.contains("timed out")) return new Disk.Refused("The connection timed out", "Время соединения вышло");
        String last = said.trim();
        last = last.substring(last.lastIndexOf('\n') + 1).trim();
        String tail = last.isEmpty() ? "" : ": " + last;
        return new Disk.Refused("Connection lost" + tail, "Соединение потеряно" + tail);
    }

    // Packets

    private static final class Body extends ByteArrayOutputStream {
        Body number(int n) {
            write(n >>> 24);
            write(n >>> 16);
            write(n >>> 8);
            write(n);
            return this;
        }

        Body wide(long n) { return number((int) (n >>> 32)).number((int) n); }

        Body bytes(byte[] b, int from, int n) {
            number(n);
            write(b, from, n);
            return this;
        }

        Body text(String s) {
            byte[] b = s.getBytes(StandardCharsets.UTF_8);
            return bytes(b, 0, b.length);
        }
    }

    private static final class Reply {
        int type;
        DataInputStream d;
        java.io.ByteArrayInputStream raw;

        int left() { return raw.available(); }
        int number() throws IOException { return d.readInt(); }

        byte[] bytes() throws IOException {
            int n = d.readInt();
            if (n < 0 || n > left()) throw new EOFException("bad length");
            byte[] b = new byte[n];
            d.readFully(b);
            return b;
        }

        String text() throws IOException { return new String(bytes(), StandardCharsets.UTF_8); }

        Attrs attrs() throws IOException {
            Attrs a = new Attrs();
            int flags = number();
            if ((flags & 1) != 0) a.size = d.readLong();
            if ((flags & 2) != 0) {
                number();
                number();
            }
            if ((flags & 4) != 0) a.mode = number();
            if ((flags & 8) != 0) {
                number();
                a.time = (number() & 0xFFFFFFFFL) * 1000;
            }
            if ((flags & 0x80000000) != 0) for (int n = number(); n > 0; n--) {
                bytes();
                bytes();
            }
            return a;
        }
    }

    private Reply receive() throws IOException {
        int n = in.readInt();
        if (n < 1 || n > PACKET) throw new EOFException("bad packet");
        Reply r = new Reply();
        r.type = in.readUnsignedByte();
        byte[] b = new byte[n - 1];
        in.readFully(b);
        r.raw = new java.io.ByteArrayInputStream(b);
        r.d = new DataInputStream(r.raw);
        return r;
    }

    /** Sends one request and returns its answer, past the request's number. */
    private Reply ask(int type, Body body) throws IOException {
        if (dead) throw new Disk.Refused("Connection lost", "Соединение потеряно");
        try {
            arm();
            int mine = ++id;
            out.writeInt(body.size() + 5);
            out.writeByte(type);
            out.writeInt(mine);
            body.writeTo(out);
            out.flush();
            Reply r = receive();
            if (r.number() != mine) throw new EOFException("answer to another request");
            deadline = 0;
            return r;
        } catch (IOException e) {
            throw broken(e);
        }
    }

    private static Disk.Refused refusal(Reply r, String path) throws IOException {
        if (r.type != STATUS) return new Disk.Refused("The server answered nonsense", "Сервер ответил непонятно");
        int code = r.number();
        String said = r.left() > 4 ? r.text() : "";
        if (code == NO_SUCH_FILE) return new Disk.Refused("It is not there: " + path, "Этого нет: " + path);
        if (code == DENIED) return new Disk.Refused("The server: no permission", "Сервер: нет доступа");
        return new Disk.Refused("The server refused: " + said, "Сервер отказал: " + said);
    }

    private void done(int type, Body body, String path) throws IOException {
        Reply r = ask(type, body);
        if (r.type == STATUS && r.number() == 0) return;
        r.raw.reset();
        r.number();
        throw refusal(r, path);
    }

    private byte[] handle(int type, Body body, String path) throws IOException {
        Reply r = ask(type, body);
        if (r.type != HANDLE) throw refusal(r, path);
        return r.bytes();
    }

    private void close(byte[] h) throws IOException { done(CLOSE, new Body().bytes(h, 0, h.length), ""); }

    // Operations

    synchronized String real(String path) throws IOException {
        Reply r = ask(REALPATH, new Body().text(path.isEmpty() ? "." : path));
        if (r.type != NAME || r.number() < 1) throw refusal(r, path);
        return r.text();
    }

    /** Null if there is nothing under this name. */
    synchronized Attrs stat(String path, boolean follow) throws IOException {
        Reply r = ask(follow ? STAT : LSTAT, new Body().text(path));
        if (r.type == ATTRS) return r.attrs();
        if (r.type == STATUS && r.number() == NO_SUCH_FILE) return null;
        r.raw.reset();
        r.number();
        throw refusal(r, path);
    }

    /** At most {@code cap} entries; {@code capped} tells that there are more. A link to a folder counts as a folder. */
    synchronized Disk.Listing list(String dir, int cap) throws IOException {
        Disk.Listing l = new Disk.Listing();
        byte[] h = handle(OPENDIR, new Body().text(dir), dir);
        List<String> links = new ArrayList<>();
        while (!l.capped) {
            Reply r = ask(READDIR, new Body().bytes(h, 0, h.length));
            if (r.type == STATUS) {
                if (r.number() == EOF) break;
                r.raw.reset();
                r.number();
                throw refusal(r, dir);
            }
            if (r.type != NAME) throw refusal(r, dir);
            int n = r.number();
            for (int i = 0; i < n; i++) {
                String name = r.text();
                r.bytes();
                Attrs a = r.attrs();
                // A name with a slash would lead out of the folder.
                if (name.equals(".") || name.equals("..") || name.isEmpty() || name.indexOf('/') >= 0 || name.indexOf(0) >= 0) continue;
                if (l.entries.size() >= cap) {
                    l.capped = true;
                    break;
                }
                if (a.link()) links.add(name);
                l.entries.add(new Disk.Entry(name, a.dir(), a.link(), a.file(), a.size, a.time));
            }
        }
        close(h);
        for (int i = 0; i < l.entries.size() && !links.isEmpty(); i++) {
            Disk.Entry e = l.entries.get(i);
            if (!e.link || links.indexOf(e.name) >= 100) continue;
            try {
                Attrs a = stat(join(dir, e.name), true);
                if (a != null) l.entries.set(i, new Disk.Entry(e.name, a.dir(), true, a.file(), a.size, a.time));
            } catch (Disk.Refused unreadable) {
                if (dead) throw unreadable;
            }
        }
        Disk.sort(l.entries, 0, false);
        return l;
    }

    static String join(String dir, String name) { return dir.endsWith("/") ? dir + name : dir + "/" + name; }

    static String parent(String path) {
        int i = path.lastIndexOf('/');
        return i <= 0 ? "/" : path.substring(0, i);
    }

    static String last(String path) { return path.substring(path.lastIndexOf('/') + 1); }

    /** Reads the whole file into {@code to}; refuses one longer than {@code max}. */
    synchronized void read(String path, OutputStream to, long max) throws IOException {
        Attrs a = stat(path, true);
        if (a == null) throw new Disk.Refused("It is not there: " + path, "Этого нет: " + path);
        if (a.mode >= 0 && !a.file()) throw new Disk.Refused("This is not an ordinary file", "Это не обычный файл");
        byte[] h = handle(OPEN, new Body().text(path).number(F_READ).number(0), path);
        for (long at = 0; ; ) {
            Reply r = ask(READ, new Body().bytes(h, 0, h.length).wide(at).number(CHUNK));
            if (r.type == STATUS) {
                if (r.number() == EOF) break;
                r.raw.reset();
                r.number();
                throw refusal(r, path);
            }
            if (r.type != DATA) throw refusal(r, path);
            byte[] b = r.bytes();
            if (b.length == 0) break;
            at += b.length;
            if (at > max) {
                close(h);
                throw new Disk.Refused("The file is too big", "Файл слишком большой");
            }
            to.write(b);
        }
        close(h);
    }

    byte[] read(String path, int max) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        read(path, b, max);
        return b.toByteArray();
    }

    /** Writes a new file and gives it these permissions; refuses if the name is taken. */
    private void create(String path, InputStream from, int mode) throws IOException {
        Body open = new Body().text(path).number(F_WRITE | F_CREAT | F_TRUNC | F_EXCL);
        if (mode < 0) open.number(0);
        else open.number(4).number(mode & 07777);
        byte[] h = handle(OPEN, open, path);
        byte[] b = new byte[CHUNK];
        long at = 0;
        for (int n; (n = from.read(b)) >= 0; at += n) if (n > 0) done(WRITE, new Body().bytes(h, 0, h.length).wide(at).bytes(b, 0, n), path);
        // The server's umask applied on creation.
        if (mode >= 0) done(FSETSTAT, new Body().bytes(h, 0, h.length).number(4).number(mode & 07777), path);
        close(h);
    }

    private static String temporary(String path) {
        return join(parent(path), ".rml-" + Long.toHexString(java.util.concurrent.ThreadLocalRandom.current().nextLong()) + ".tmp");
    }

    private void quietly(String path) {
        try {
            if (!dead) done(REMOVE, new Body().text(path), path);
        } catch (IOException e) {
            Hooks.debug("sftp: left behind " + path);
        }
    }

    /**
     * Writes a file through a temporary one that takes its place at once, keeping its permissions; a link stays and
     * its target is written. The original is whole whatever fails.
     *
     * @param replace false to refuse if the name is taken
     */
    synchronized void put(String path, InputStream from, boolean replace) throws IOException {
        Attrs old = stat(path, false);
        if (old != null && !replace) throw new Disk.Refused(last(path) + " already exists", last(path) + " уже есть");
        if (old != null && old.link()) {
            path = real(path);
            old = stat(path, false);
        }
        if (old != null && old.mode >= 0 && !old.file()) throw new Disk.Refused("This is not an ordinary file", "Это не обычный файл");
        if (old != null && old.mode >= 0 && (old.mode & 0222) == 0) throw new Disk.Refused("The file is write protected", "Файл защищён от записи");
        String tmp = temporary(path);
        boolean moved = false;
        try {
            create(tmp, from, old == null ? -1 : old.mode);
            if (old == null) done(RENAME, new Body().text(tmp).text(path), path);
            else if (posixRename) done(EXTENDED, new Body().text("posix-rename@openssh.com").text(tmp).text(path), path);
            else swap(tmp, path);
            moved = true;
        } finally {
            if (!moved) quietly(tmp);
        }
    }

    /** For servers without an overwriting rename: the old file steps aside and comes back if the new one cannot. */
    private void swap(String tmp, String path) throws IOException {
        String aside = temporary(path);
        done(RENAME, new Body().text(path).text(aside), path);
        try {
            done(RENAME, new Body().text(tmp).text(path), path);
        } catch (IOException e) {
            if (dead) throw new Disk.Refused("Connection lost; the old file is now " + aside, "Связь прервалась; прежний файл теперь " + aside);
            done(RENAME, new Body().text(aside).text(path), path);
            throw e;
        }
        quietly(aside);
    }

    synchronized void rename(String from, String to) throws IOException {
        if (stat(to, false) != null) throw new Disk.Refused(last(to) + " already exists", last(to) + " уже есть");
        done(RENAME, new Body().text(from).text(to), from);
    }

    synchronized void mkdir(String path) throws IOException {
        if (stat(path, false) != null) throw new Disk.Refused(last(path) + " already exists", last(path) + " уже есть");
        done(MKDIR, new Body().text(path).number(0), path);
    }

    /** A file, a link itself or an empty folder; there is no undo. */
    synchronized void delete(String path) throws IOException {
        Attrs a = stat(path, false);
        if (a == null) throw new Disk.Refused("It is not there any more", "Этого уже нет");
        try {
            done(a.dir() ? RMDIR : REMOVE, new Body().text(path), path);
        } catch (Disk.Refused e) {
            if (a.dir() && !dead) throw new Disk.Refused("The folder was not deleted: only empty folders can be", "Папка не удалена: удаляются только пустые папки");
            throw e;
        }
    }
}
