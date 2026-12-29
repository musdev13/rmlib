package rml.ingame;

import java.io.DataInputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.GZIPInputStream;

/** Alpha atlas baked by tools/Bake.java. The texel at (1, 1) is solid, so plain rectangles share the texture. */
final class Font {
    static final class Glyph { int x, y, w, h, dx, dy, advance; }

    final int width, height, line;
    final Map<Integer, Glyph> glyphs = new HashMap<>();
    private final byte[] alpha;

    Font() throws java.io.IOException {
        try (DataInputStream in = new DataInputStream(new GZIPInputStream(ClassLoader.getSystemResourceAsStream("rml/ingame/font.bin")))) {
            width = in.readShort();
            height = in.readShort();
            line = in.readShort();
            for (int n = in.readShort(); n > 0; n--) {
                Glyph g = new Glyph();
                int cp = in.readUnsignedShort();
                g.x = in.readShort();
                g.y = in.readShort();
                g.w = in.readShort();
                g.h = in.readShort();
                g.dx = in.readShort();
                g.dy = in.readShort();
                g.advance = in.readShort();
                glyphs.put(cp, g);
            }
            in.readFully(alpha = new byte[width * height]);
        }
    }

    Glyph glyph(int cp) {
        Glyph g = glyphs.get(cp);
        return g != null ? g : glyphs.get((int) '?');
    }

    ByteBuffer rgba() {
        ByteBuffer b = ByteBuffer.allocateDirect(alpha.length * 4).order(ByteOrder.nativeOrder());
        for (byte a : alpha) b.put((byte) -1).put((byte) -1).put((byte) -1).put(a);
        b.flip();
        return b;
    }
}
