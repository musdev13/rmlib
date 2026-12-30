package rml.ingame;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.Charset;
import java.nio.charset.CharsetDecoder;
import java.nio.charset.CharsetEncoder;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.StandardOpenOption;
import java.util.Arrays;

/**
 * A text file as it was read, so that it can be written back the same way: encoding, byte order mark and line endings.
 * In {@link #text} lines end with "\n" alone; a file that mixes endings keeps its "\r" in the text.
 */
final class TextFile {
    static final int LIMIT = 1 << 20;
    static final String BACKUP = ".rml-bak";

    /** The file that is written, behind any links. */
    final Path path;
    String text;
    Charset charset = StandardCharsets.UTF_8;
    boolean bom, binary;
    /** Only the start of the file was read. */
    boolean cut;
    String eol = "\n";
    /** What is on the disk as far as we know. */
    private byte[] disk;

    private TextFile(Path path) { this.path = path; }

    static TextFile load(Path p) throws IOException {
        TextFile f = new TextFile(p.toRealPath());
        byte[] b = Disk.head(f.path, LIMIT + 1);
        f.cut = b.length > LIMIT;
        if (f.cut) b = Arrays.copyOf(b, LIMIT);
        f.disk = b;
        f.decode(b);
        return f;
    }

    private void decode(byte[] b) {
        int skip = 0;
        if (b.length >= 3 && b[0] == (byte) 0xEF && b[1] == (byte) 0xBB && b[2] == (byte) 0xBF) skip = 3;
        else if (b.length >= 2 && (b[0] == (byte) 0xFF && b[1] == (byte) 0xFE || b[0] == (byte) 0xFE && b[1] == (byte) 0xFF)) {
            skip = 2;
            charset = b[0] == (byte) 0xFF ? StandardCharsets.UTF_16LE : StandardCharsets.UTF_16BE;
        }
        bom = skip > 0;
        String s = strict(charset, b, skip, cut);
        if (charset == StandardCharsets.UTF_8) {
            for (int i = skip; i < Math.min(b.length, 8192); i++) binary |= b[i] >= 0 && b[i] < 32 && "\t\n\r\f\u001b".indexOf(b[i]) < 0;
            // Latin-1 gives every byte a character, so whatever this is survives a save unchanged.
            if (s == null) {
                charset = StandardCharsets.ISO_8859_1;
                s = new String(b, skip, b.length - skip, charset);
            }
        } else if (s == null) {
            binary = true;
        }
        text = binary ? "" : s;
        int crlf = 0, cr = 0, lf = 0;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '\r' && i + 1 < text.length() && text.charAt(i + 1) == '\n') { crlf++; i++; }
            else if (c == '\r') cr++;
            else if (c == '\n') lf++;
        }
        if (crlf > 0 && cr == 0 && lf == 0) eol = "\r\n";
        else if (cr > 0 && crlf == 0 && lf == 0) eol = "\r";
        if (!eol.equals("\n")) text = text.replace(eol, "\n");
    }

    /** Null if the bytes are not in this encoding; a cut file may end in half a character. */
    private static String strict(Charset c, byte[] b, int skip, boolean cut) {
        CharsetDecoder d = c.newDecoder().onMalformedInput(CodingErrorAction.REPORT).onUnmappableCharacter(CodingErrorAction.REPORT);
        ByteBuffer in = ByteBuffer.wrap(b, skip, b.length - skip);
        java.nio.CharBuffer out = java.nio.CharBuffer.allocate(b.length + 1);
        if (d.decode(in, out, !cut).isError()) return null;
        out.flip();
        return out.toString();
    }

    boolean readOnly() { return binary || cut; }

    boolean changedOnDisk() throws IOException {
        try {
            return !Arrays.equals(Disk.head(path, LIMIT + 1), disk);
        } catch (NoSuchFileException e) {
            return true;
        } catch (Disk.Refused e) {
            return true;
        }
    }

    byte[] encode(String t) throws Disk.Refused {
        if (!eol.equals("\n")) t = t.replace("\n", eol);
        CharsetEncoder e = charset.newEncoder().onMalformedInput(CodingErrorAction.REPORT).onUnmappableCharacter(CodingErrorAction.REPORT);
        try {
            ByteBuffer out = e.encode(java.nio.CharBuffer.wrap(t));
            byte[] mark = !bom ? new byte[0] : charset == StandardCharsets.UTF_8 ? new byte[] {(byte) 0xEF, (byte) 0xBB, (byte) 0xBF}
                    : charset == StandardCharsets.UTF_16LE ? new byte[] {(byte) 0xFF, (byte) 0xFE} : new byte[] {(byte) 0xFE, (byte) 0xFF};
            byte[] b = Arrays.copyOf(mark, mark.length + out.remaining());
            out.get(b, mark.length, out.remaining());
            return b;
        } catch (CharacterCodingException x) {
            throw new Disk.Refused("This file is " + charset.name() + " and cannot hold some of the letters typed", "Кодировка файла " + charset.name() + " не вмещает часть букв");
        }
    }

    /**
     * Writes atomically: first the old content into the one backup copy, then the new one into a temporary file that
     * takes the file's place. Refuses if the file is not what was read.
     */
    void save(String t) throws IOException {
        if (readOnly()) throw new Disk.Refused("This file is read only here", "Этот файл здесь только для чтения");
        byte[] next = encode(t);
        if (changedOnDisk()) throw new Disk.Refused("The file changed on disk since it was opened", "Файл на диске изменился после открытия");
        if (!Files.isWritable(path)) throw new Disk.Refused("The file is write protected", "Файл защищён от записи");
        replace(path.resolveSibling(path.getFileName() + BACKUP), disk, path);
        replace(path, next, path);
        disk = next;
        text = t;
    }

    private static void replace(Path to, byte[] content, Path like) throws IOException {
        Path tmp = Files.createTempFile(to.getParent(), ".rml-", ".tmp");
        try {
            try (FileChannel c = FileChannel.open(tmp, StandardOpenOption.WRITE)) {
                for (ByteBuffer b = ByteBuffer.wrap(content); b.hasRemaining(); ) c.write(b);
                c.force(true);
            }
            try {
                Files.setPosixFilePermissions(tmp, Files.getPosixFilePermissions(like));
            } catch (UnsupportedOperationException notPosix) {
                // Windows: the folder's rules apply.
            }
            try {
                Files.move(tmp, to, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
            } catch (AtomicMoveNotSupportedException e) {
                Files.move(tmp, to, StandardCopyOption.REPLACE_EXISTING);
            }
        } finally {
            Files.deleteIfExists(tmp);
        }
    }
}
