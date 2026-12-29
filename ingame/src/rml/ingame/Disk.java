package rml.ingame;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.DirectoryStream;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.FileVisitResult;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.SimpleFileVisitor;
import java.nio.file.StandardCopyOption;
import java.nio.file.attribute.BasicFileAttributes;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.Date;
import java.util.List;
import java.util.Locale;

/**
 * Everything the Files section does on the disk. Nothing here deletes for good, overwrites on its own or follows a
 * symlink while copying or moving.
 */
final class Disk {
    static final String TRASH = ".rml-trash";
    static final int CAP = 2000;
    private static final int SCAN = 100000;

    /** A message for the player, in both languages. */
    static final class Refused extends IOException {
        final String en, ru;

        Refused(String en, String ru) {
            super(en);
            this.en = en;
            this.ru = ru;
        }
    }

    static final class Entry {
        final String name;
        final boolean dir, link, file;
        final long size, time;

        Entry(String name, boolean dir, boolean link, boolean file, long size, long time) {
            this.name = name;
            this.dir = dir;
            this.link = link;
            this.file = file;
            this.size = size;
            this.time = time;
        }
    }

    static final class Listing {
        final List<Entry> entries = new ArrayList<>();
        /** Whether there is more than was listed. */
        boolean capped;
    }

    /** Something that can be taken back: {@code now} goes to {@code before}, or to the trash if there was nothing. */
    static final class Step {
        final Path now, before;

        Step(Path now, Path before) {
            this.now = now;
            this.before = before;
        }
    }

    private Disk() {}

    /** The folder the game runs in: what it was given as --gameDir, else where it was started. */
    static Path gameDir(String command, String cwd) {
        int at = command == null ? -1 : command.indexOf("--gameDir ");
        if (at >= 0) {
            // The command line joins the arguments with spaces; the longest part that is a folder is the folder.
            String rest = command.substring(at + 10);
            int end = rest.indexOf(" --");
            while (end >= 0) {
                File f = new File(rest.substring(0, end));
                if (f.isDirectory()) return f.toPath().toAbsolutePath().normalize();
                end = rest.indexOf(" --", end + 1);
            }
            for (String s = rest; !s.isEmpty(); s = s.substring(0, Math.max(0, s.lastIndexOf(' ')))) {
                if (new File(s).isDirectory()) return new File(s).toPath().toAbsolutePath().normalize();
            }
        }
        return Paths.get(cwd).toAbsolutePath().normalize();
    }

    /** What was typed into the path bar: absolute, "~" for the home folder, or relative to the current one. */
    static Path resolve(Path current, String home, String typed) throws Refused {
        String t = typed.trim();
        if (t.equals("~") || t.startsWith("~/") || t.startsWith("~\\")) t = home + t.substring(1);
        try {
            return current.resolve(t).toAbsolutePath().normalize();
        } catch (java.nio.file.InvalidPathException e) {
            throw new Refused("This is not a path", "Это не путь");
        }
    }

    /** A name for one new entry of a folder. */
    static Path child(Path dir, String name) throws Refused {
        if (name.trim().isEmpty()) throw new Refused("The name is empty", "Имя пустое");
        if (name.equals(".") || name.equals("..") || name.matches("(?s).*[\\\\/:*?\"<>|\\x00-\\x1f].*")) throw new Refused("The name has a forbidden character", "В имени есть запрещённый символ");
        try {
            return dir.resolve(name);
        } catch (java.nio.file.InvalidPathException e) {
            throw new Refused("The name has a forbidden character", "В имени есть запрещённый символ");
        }
    }

    static boolean exists(Path p) { return Files.exists(p, LinkOption.NOFOLLOW_LINKS); }

    /** Folders first, then by name. Only names with {@code filter} in them, at most {@code cap}. */
    static Listing list(Path dir, String filter, int cap) throws IOException {
        Listing l = new Listing();
        String want = filter.toLowerCase(Locale.ROOT);
        int seen = 0;
        try (DirectoryStream<Path> s = Files.newDirectoryStream(dir)) {
            for (Path p : s) {
                String name = String.valueOf(p.getFileName());
                if (++seen > SCAN) l.capped = true;
                else if (!name.toLowerCase(Locale.ROOT).contains(want)) continue;
                else if (l.entries.size() >= cap) l.capped = true;
                else l.entries.add(entry(p, name));
                if (l.capped) break;
            }
        } catch (java.nio.file.DirectoryIteratorException e) {
            throw e.getCause();
        }
        sort(l.entries, 0, false);
        return l;
    }

    static Entry entry(Path p, String name) {
        try {
            BasicFileAttributes a = Files.readAttributes(p, BasicFileAttributes.class, LinkOption.NOFOLLOW_LINKS);
            boolean link = a.isSymbolicLink();
            if (link) {
                try {
                    a = Files.readAttributes(p, BasicFileAttributes.class);
                } catch (IOException broken) {
                    return new Entry(name, false, true, false, 0, 0);
                }
            }
            return new Entry(name, a.isDirectory(), link, a.isRegularFile(), a.size(), a.lastModifiedTime().toMillis());
        } catch (IOException e) {
            return new Entry(name, false, false, false, 0, 0);
        }
    }

    /** @param by 0 name, 1 size, 2 date; folders stay first */
    static void sort(List<Entry> l, int by, boolean back) {
        Comparator<Entry> c = (a, b) -> by == 1 ? Long.compare(b.size, a.size) : by == 2 ? Long.compare(b.time, a.time) : 0;
        c = c.thenComparing((a, b) -> a.name.compareToIgnoreCase(b.name));
        final Comparator<Entry> inner = back ? c.reversed() : c;
        Collections.sort(l, (a, b) -> a.dir != b.dir ? (a.dir ? -1 : 1) : inner.compare(a, b));
    }

    static String size(long n) {
        if (n < 1024) return n + " B";
        if (n < 1024 * 1024) return String.format(Locale.ROOT, "%.1f KB", n / 1024.0);
        if (n < 1024L * 1024 * 1024) return String.format(Locale.ROOT, "%.1f MB", n / 1048576.0);
        return String.format(Locale.ROOT, "%.1f GB", n / 1073741824.0);
    }

    static String date(long t) { return t == 0 ? "" : new SimpleDateFormat("yyyy-MM-dd HH:mm").format(new Date(t)); }

    /** Up to {@code max} bytes from the start of a regular file. */
    static byte[] head(Path p, int max) throws IOException {
        if (!Files.isRegularFile(p)) throw new Refused("This is not an ordinary file", "Это не обычный файл");
        try (InputStream in = Files.newInputStream(p)) {
            byte[] b = new byte[(int) Math.min(max, Math.max(4096, Files.size(p) + 1))];
            int n = 0;
            for (int r; n < b.length && (r = in.read(b, n, b.length - n)) >= 0; ) n += r;
            return java.util.Arrays.copyOf(b, n);
        }
    }

    // Changes

    /** Moves without ever replacing; the two paths must be on one disk. */
    private static void move(Path from, Path to) throws IOException {
        if (exists(to)) throw new Refused(to.getFileName() + " already exists", to.getFileName() + " уже есть");
        try {
            Files.move(from, to, StandardCopyOption.ATOMIC_MOVE);
        } catch (AtomicMoveNotSupportedException e) {
            throw new Refused("That is on another disk", "Это на другом диске");
        }
    }

    static Step rename(Path from, String name) throws IOException {
        Path to = child(from.getParent(), name);
        // Only the case differs: on such disks the old file "exists" under the new name.
        if (exists(to) && !(to.toString().equalsIgnoreCase(from.toString()) && Files.isSameFile(from, to))) throw new Refused(name + " already exists", name + " уже есть");
        Files.move(from, to, StandardCopyOption.ATOMIC_MOVE);
        return new Step(to, from);
    }

    static Step folder(Path dir, String name) throws IOException {
        Path p = child(dir, name);
        try {
            Files.createDirectory(p);
        } catch (FileAlreadyExistsException e) {
            throw new Refused(name + " already exists", name + " уже есть");
        }
        return new Step(p, null);
    }

    /** Copies a file or a folder with its contents; links are copied as links, pipes and devices are left out. */
    static Step copy(final Path from, final Path to) throws IOException {
        if (exists(to)) throw new Refused(to.getFileName() + " already exists", to.getFileName() + " уже есть");
        boolean tree = Files.isDirectory(from, LinkOption.NOFOLLOW_LINKS);
        if (tree && to.getParent() != null && to.getParent().toRealPath().startsWith(from.toRealPath())) throw new Refused("A folder cannot be copied into itself", "Нельзя скопировать папку в неё саму");
        Files.walkFileTree(from, new SimpleFileVisitor<Path>() {
            @Override public FileVisitResult preVisitDirectory(Path d, BasicFileAttributes a) throws IOException {
                Files.createDirectory(to.resolve(from.relativize(d)));
                return FileVisitResult.CONTINUE;
            }

            @Override public FileVisitResult visitFile(Path f, BasicFileAttributes a) throws IOException {
                if (a.isRegularFile() || a.isSymbolicLink()) Files.copy(f, f.equals(from) ? to : to.resolve(from.relativize(f)), LinkOption.NOFOLLOW_LINKS, StandardCopyOption.COPY_ATTRIBUTES);
                return FileVisitResult.CONTINUE;
            }
        });
        return new Step(to, null);
    }

    /**
     * Moves into the menu's trash in the game's folder, under its whole old path. From another disk it goes into a
     * trash folder next to where it was.
     */
    static Step trash(Path game, Path item) throws IOException {
        item = item.toAbsolutePath().normalize();
        if (item.getParent() == null || game.startsWith(item)) throw new Refused("The game's own folder cannot be deleted", "Папку самой игры удалить нельзя");
        if (!exists(item)) throw new Refused("It is not there any more", "Этого уже нет");
        String stamp = new SimpleDateFormat("yyyyMMdd-HHmmss-SSS").format(new Date());
        Path trash = game.resolve(TRASH);
        if (!trash.startsWith(item) && !item.equals(trash)) {
            String root = item.getRoot().toString().replaceAll("[^A-Za-z0-9]", "");
            Path inside = item.getRoot().relativize(item);
            Path to = unique(trash.resolve(stamp), root.isEmpty() ? inside : Paths.get(root).resolve(inside));
            Files.createDirectories(to.getParent());
            try {
                move(item, to);
                return new Step(to, item);
            } catch (Refused e) {
                // Another disk; fall through to a trash next to it.
            }
        }
        Path to = unique(item.getParent().resolve(TRASH).resolve(stamp), item.getFileName());
        if (to.startsWith(item)) throw new Refused("The trash cannot be put into itself", "Корзину нельзя положить в неё саму");
        Files.createDirectories(to.getParent());
        move(item, to);
        return new Step(to, item);
    }

    private static Path unique(Path stamp, Path inside) {
        Path to = stamp.resolve(inside);
        for (int i = 2; exists(to); i++) to = stamp.resolveSibling(stamp.getFileName() + "-" + i).resolve(inside);
        return to;
    }

    static void undo(Path game, Step s) throws IOException {
        if (s.before == null) {
            trash(game, s.now);
            return;
        }
        boolean caseOnly = s.now.toString().equalsIgnoreCase(s.before.toString()) && exists(s.before) && Files.isSameFile(s.now, s.before);
        if (caseOnly) Files.move(s.now, s.before, StandardCopyOption.ATOMIC_MOVE);
        else {
            Files.createDirectories(s.before.getParent());
            move(s.now, s.before);
        }
    }
}
