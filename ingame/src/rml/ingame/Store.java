package rml.ingame;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * A list kept in a file of the menu's own folder in the game's directory. It is read anew for every use; a file that
 * cannot be read is never written over; a write is atomic and leaves the one before as ".bak".
 */
final class Store {
    final Path file;

    Store(Path file) { this.file = file; }

    static Store of(String name) {
        return new Store(Disk.gameDir(System.getProperty("sun.java.command"), System.getProperty("user.dir", ".")).resolve(".rml-menu").resolve(name));
    }

    List<Map<String, Object>> load() throws ItemData.Problem {
        List<Map<String, Object>> l = new ArrayList<>();
        try {
            if (!Files.exists(file)) return l;
            Map<String, Object> all = Snbt.parse(new String(Files.readAllBytes(file), StandardCharsets.UTF_8));
            for (Object o : Json.list(all.get("list"))) {
                if (Json.map(o) == null) throw new IOException("not a list of entries");
                l.add(Json.map(o));
            }
            return l;
        } catch (IOException | Snbt.Bad | RuntimeException e) {
            throw new ItemData.Problem("Cannot read " + file.getFileName() + "; it is left as it is", "Не читается " + file.getFileName() + ": файл не тронут");
        }
    }

    void save(List<Map<String, Object>> list) throws ItemData.Problem {
        try {
            Files.createDirectories(file.getParent());
            Path tmp = Files.createTempFile(file.getParent(), ".rml-", ".tmp");
            try {
                Files.write(tmp, Snbt.line(Banner.map("list", new ArrayList<Object>(list))).getBytes(StandardCharsets.UTF_8));
                if (Files.exists(file)) Files.copy(file, file.resolveSibling(file.getFileName() + ".bak"), StandardCopyOption.REPLACE_EXISTING);
                try {
                    Files.move(tmp, file, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
                } catch (AtomicMoveNotSupportedException e) {
                    Files.move(tmp, file, StandardCopyOption.REPLACE_EXISTING);
                }
            } finally {
                Files.deleteIfExists(tmp);
            }
        } catch (IOException e) {
            throw new ItemData.Problem("Cannot save " + file.getFileName(), "Не удалось сохранить " + file.getFileName());
        }
    }
}
