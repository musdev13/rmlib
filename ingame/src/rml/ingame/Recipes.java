package rml.ingame;

import java.io.File;
import java.io.IOException;
import java.net.JarURLConnection;
import java.net.URL;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Callable;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;

/**
 * Loads the book for the running version on a thread of its own. Whatever belongs to the game is read in small steps
 * on the game's thread, between two frames, so that nothing changes while it is read and no frame waits long.
 */
final class Recipes {
    enum State { LOADING, READY, EMPTY, FAILED }

    /** Runs a piece of work on the game's thread and waits for it. */
    interface Game {
        <T> T run(Callable<T> work) throws Exception;
    }

    private static final long FRAME_NANOS = 3_000_000;
    private static final String[] STONE = {"block.minecraft.stone", "tile.stone.name", "tile.stone.stone.name"};

    volatile State state = State.LOADING;
    volatile Book book;
    /** Whether the game speaks Russian; our own words follow it. */
    static volatile boolean russian;
    /** Whether the book came from the files of the game, which do not contain what a server or mod adds. */
    volatile boolean fromFiles;

    private final ExecutorService worker = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "rml-ingame recipes");
        t.setDaemon(true);
        t.setPriority(Thread.MIN_PRIORITY);
        return t;
    });
    private final ArrayDeque<Runnable> frame = new ArrayDeque<>();
    private final Icons icons = new Icons();
    private String stone;
    /** Where the live recipes of the book came from; a new world or server has another. */
    private Object source;
    private boolean busy, logged;

    static String stone(Map<?, ?> m) {
        for (String k : STONE) if (m.get(k) instanceof String) return (String) m.get(k);
        return null;
    }

    /** Whether options.txt asks for Russian; null if it names no language, as in the versions before there was a choice. */
    static Boolean russian(List<String> options) {
        for (String line : options) if (line.startsWith("lang:")) return line.substring(5).trim().toLowerCase(java.util.Locale.ROOT).startsWith("ru");
        return null;
    }

    private static Boolean spoken() {
        try {
            java.nio.file.Path dir = Disk.gameDir(System.getProperty("sun.java.command"), System.getProperty("user.dir", "."));
            byte[] all = java.nio.file.Files.readAllBytes(dir.resolve("options.txt"));
            return russian(java.util.Arrays.asList(new String(all, java.nio.charset.StandardCharsets.UTF_8).split("\\R")));
        } catch (IOException | RuntimeException e) {
            return null;
        }
    }

    /** Called when the menu opens: loads what is missing, and again if the game's language changed. */
    synchronized void open() {
        Boolean said = spoken();
        if (said != null) russian = said;
        if (busy || state == State.FAILED) return;
        busy = true;
        worker.execute(() -> {
            try {
                if (state != State.READY || changed() || fromFiles && LiveRecipes.moved(this::onGame, source)) load();
            } catch (Live.NotYet e) {
                state = State.EMPTY;
                Hooks.debug("recipes: " + e.getMessage());
            } catch (Throwable t) {
                state = State.FAILED;
                if (!logged) {
                    System.err.println("[rml-ingame] recipes could not be read in this version");
                    t.printStackTrace();
                }
                logged = true;
            } finally {
                busy = false;
            }
        });
    }

    /** Called on the game's thread in every frame of the open menu. */
    void pump() {
        long end = System.nanoTime() + FRAME_NANOS;
        do {
            Runnable r;
            synchronized (frame) { r = frame.poll(); }
            if (r == null) return;
            r.run();
        } while (System.nanoTime() < end);
    }

    /** Draws an item's picture on the worker; {@code done} gets null if there is none. */
    void picture(Book.Item item, int size, java.util.function.Consumer<Png> done) {
        worker.execute(() -> {
            Png p = null;
            try {
                p = icons.draw(item.icon, size);
            } catch (Throwable t) {
                Hooks.debug("cannot draw " + item.id + ": " + t);
            }
            final Png q = p;
            synchronized (frame) { frame.add(() -> done.accept(q)); }
        });
    }

    /** Does other slow work after what is waiting already. */
    void later(Runnable work) { worker.execute(work); }

    private <T> T onGame(final Callable<T> work) throws Exception {
        final CountDownLatch ready = new CountDownLatch(1);
        final Object[] out = new Object[2];
        synchronized (frame) {
            frame.add(() -> {
                try {
                    out[0] = work.call();
                } catch (Throwable t) {
                    out[1] = t;
                }
                ready.countDown();
            });
        }
        ready.await();
        if (out[1] instanceof Exception) throw (Exception) out[1];
        if (out[1] != null) throw new IOException((Throwable) out[1]);
        @SuppressWarnings("unchecked") T t = (T) out[0];
        return t;
    }

    private Live live() { return new Live(this::onGame); }

    private boolean changed() throws Exception {
        Map<?, ?> now = onGame(Live::languageAgain);
        return now != null && !java.util.Objects.equals(stone(now), stone);
    }

    private void load() throws Throwable {
        long start = System.nanoTime();
        if (state != State.READY) state = State.LOADING;
        Live live = live();
        Map<?, ?> language = live.language();
        Map<String, String> english = english();
        stone = language == null ? null : stone(language);
        if (spoken() == null) russian = stone != null && stone.codePoints().anyMatch(c -> c >= 0x400 && c < 0x460);
        Book b = new Book();
        boolean files = JsonRecipes.read(new GameFiles(), b);
        if (files) source = LiveRecipes.merge(this::onGame, new GameFiles(), b);
        if (files && english.containsKey(STONE[0])) modern(b, language, english);
        else if (files) live.complete(b, language, english);
        else live.read(b, language, english);
        b.finish();
        if (b.recipes.isEmpty()) throw new IOException("no recipes");
        fromFiles = files;
        book = b;
        state = State.READY;
        Hooks.debug("recipes: " + b.recipes.size() + " read" + (files ? " from files" : " from the game") + ", " + b.skipped + " left out, "
                + b.search("").size() + " items, stone is " + stone + ", " + (System.nanoTime() - start) / 1000000 + " ms");
    }

    private void modern(Book b, Map<?, ?> language, Map<String, String> english) throws IOException {
        // Every item has a name and a model of the same id; blocks without an item lack the model.
        for (String path : new GameFiles().list("assets/minecraft/models/item/")) {
            String id = path.substring(path.lastIndexOf('/') + 1, path.length() - 5);
            if (!id.equals("air") && (english.containsKey("item.minecraft." + id) || english.containsKey("block.minecraft." + id))) b.item("minecraft:" + id);
        }
        for (Book.Item i : b.items.values()) {
            String key = i.id.replace(':', '.').replace('/', '.');
            String en = null, now = null;
            for (String k : new String[] {"item." + key, "block." + key}) {
                if (en == null) en = english.get(k);
                if (now == null && language != null) now = (String) language.get(k);
            }
            i.english = en != null ? en : i.id;
            i.name = now != null ? now : i.english;
            i.icon = Icons.model(i.id, i.id);
        }
    }

    /** The English names in the game's own file; empty if this version has none. */
    private static Map<String, String> english() throws IOException {
        Map<String, String> m = new HashMap<>();
        String json = Art.text("assets/minecraft/lang/en_us.json");
        if (json != null) {
            for (Map.Entry<String, Object> e : Json.map(Json.parse(json)).entrySet()) if (e.getValue() instanceof String) m.put(e.getKey(), (String) e.getValue());
            return m;
        }
        String text = null;
        for (String p : new String[] {"assets/minecraft/lang/en_us.lang", "assets/minecraft/lang/en_US.lang", "lang/en_US.lang"}) if (text == null) text = Art.text(p);
        if (text != null) for (String line : text.split("\r?\n")) {
            int i = line.indexOf('=');
            if (i > 0 && !line.startsWith("#")) m.put(line.substring(0, i).trim(), line.substring(i + 1).trim());
        }
        return m;
    }

    /** The archive that holds the game's recipes, listed through the class loader so that every launcher's layout works. */
    private static final class GameFiles implements JsonRecipes.Files {
        private final Map<String, List<String>> lists = new LinkedHashMap<>();

        @Override public List<String> list(String folder) throws IOException {
            List<String> l = lists.get(folder);
            if (l != null) return l;
            l = new ArrayList<>();
            String probe = folder + "chest.json";
            URL url = Live.loader().getResource(probe);
            if (url != null && url.openConnection() instanceof JarURLConnection) {
                JarURLConnection c = (JarURLConnection) url.openConnection();
                // Own copy: closing the shared one would pull it away from the game.
                c.setUseCaches(false);
                try (JarFile jar = c.getJarFile()) {
                    names(jar, folder, l);
                }
            } else if (url != null) {
                // Some mod loaders answer with addresses of their own; the file itself is on the class path.
                for (String p : System.getProperty("java.class.path", "").split(File.pathSeparator)) {
                    if (!p.endsWith(".jar") || !l.isEmpty()) continue;
                    try (JarFile jar = new JarFile(p)) {
                        if (jar.getEntry(probe) != null) names(jar, folder, l);
                    } catch (IOException e) {
                        // Not a readable archive.
                    }
                }
                if (l.isEmpty()) throw new IOException("cannot list " + url);
            }
            lists.put(folder, l);
            return l;
        }

        private static void names(JarFile jar, String folder, List<String> out) {
            for (JarEntry e : Collections.list(jar.entries())) if (e.getName().startsWith(folder) && e.getName().endsWith(".json")) out.add(e.getName());
        }

        @Override public String read(String path) throws IOException { return Art.text(path); }
    }
}
