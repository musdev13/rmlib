package rml.ingame;

import java.util.concurrent.Callable;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ThreadFactory;
import java.util.function.BiConsumer;

/** Disk work off the game's thread. What comes back is handled on the game's thread, in {@link #pump}. */
final class Work {
    private final ConcurrentLinkedQueue<Runnable> back = new ConcurrentLinkedQueue<>();
    private final ThreadFactory threads = r -> {
        Thread t = new Thread(r, "rml-ingame disk");
        t.setDaemon(true);
        return t;
    };
    /** Reading may hang on a dead network disk, so each read gets a thread of its own; changes go one at a time. */
    private final ExecutorService reads = Executors.newCachedThreadPool(threads), writes = Executors.newSingleThreadExecutor(threads);

    <T> void read(Callable<T> job, BiConsumer<T, Throwable> then) { run(reads, job, then); }

    <T> void write(Callable<T> job, BiConsumer<T, Throwable> then) { run(writes, job, then); }

    private <T> void run(ExecutorService on, Callable<T> job, BiConsumer<T, Throwable> then) {
        on.execute(() -> {
            try {
                T t = job.call();
                back.add(() -> then.accept(t, null));
            } catch (Throwable e) {
                back.add(() -> then.accept(null, e));
            }
        });
    }

    void pump() {
        for (Runnable r; (r = back.poll()) != null; ) r.run();
    }

    static String why(Throwable e) {
        if (e instanceof Disk.Refused) return RecipesView.tr(((Disk.Refused) e).en, ((Disk.Refused) e).ru);
        if (e instanceof java.nio.file.AccessDeniedException) return RecipesView.tr("No permission", "Нет доступа");
        if (e instanceof java.nio.file.NoSuchFileException) return RecipesView.tr("It is not there any more", "Этого уже нет");
        Hooks.debug("disk: " + e);
        return RecipesView.tr("The disk said no: ", "Диск не дал: ") + e.getClass().getSimpleName();
    }
}
