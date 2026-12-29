package rml.ingame;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.zip.InflaterInputStream;

/** Small PNG reader (no interlace, up to 8 bits), so that AWT is not loaded next to GLFW or SDL. */
final class Png {
    final int w, h;
    /** 0xAARRGGBB */
    final int[] px;

    Png(int w, int h) {
        this.w = w;
        this.h = h;
        px = new int[w * h];
    }

    static Png read(InputStream raw) throws IOException {
        try (DataInputStream in = new DataInputStream(raw)) {
            if (in.readLong() != 0x89504E470D0A1A0AL) throw new IOException("not a PNG");
            int bits = 0, type = 0;
            byte[] pal = null, trns = null;
            Png p = null;
            ByteArrayOutputStream data = new ByteArrayOutputStream();
            while (true) {
                int len = in.readInt(), tag = in.readInt();
                byte[] b = new byte[len];
                in.readFully(b);
                in.readInt();
                if (tag == 0x49484452) {
                    int w = int32(b, 0), h = int32(b, 4);
                    bits = b[8];
                    type = b[9];
                    if (bits > 8 || b[12] != 0 || w > 4096 || h > 4096) throw new IOException("unsupported PNG");
                    p = new Png(w, h);
                } else if (tag == 0x504C5445) pal = b;
                else if (tag == 0x74524E53) trns = b;
                else if (tag == 0x49444154) data.write(b);
                else if (tag == 0x49454E44) break;
            }
            p.decode(data.toByteArray(), bits, type, pal, trns);
            return p;
        }
    }

    private static int int32(byte[] b, int i) {
        return (b[i] & 255) << 24 | (b[i + 1] & 255) << 16 | (b[i + 2] & 255) << 8 | b[i + 3] & 255;
    }

    private void decode(byte[] z, int bits, int type, byte[] pal, byte[] trns) throws IOException {
        int channels = type == 2 ? 3 : type == 4 ? 2 : type == 6 ? 4 : 1;
        int step = Math.max(1, channels * bits / 8), row = (w * channels * bits + 7) / 8;
        DataInputStream in = new DataInputStream(new InflaterInputStream(new java.io.ByteArrayInputStream(z)));
        byte[] prev = new byte[row], cur = new byte[row];
        for (int y = 0; y < h; y++) {
            int filter = in.readUnsignedByte();
            in.readFully(cur);
            for (int i = 0; i < row; i++) {
                int a = i >= step ? cur[i - step] & 255 : 0, b = prev[i] & 255, c = i >= step ? prev[i - step] & 255 : 0, add = 0;
                if (filter == 1) add = a;
                else if (filter == 2) add = b;
                else if (filter == 3) add = (a + b) / 2;
                else if (filter == 4) {
                    int pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c);
                    add = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
                }
                cur[i] += add;
            }
            for (int x = 0; x < w; x++) {
                int v0 = sample(cur, x * channels, bits), rgb, alpha = 255;
                if (type == 3) {
                    rgb = (pal[v0 * 3] & 255) << 16 | (pal[v0 * 3 + 1] & 255) << 8 | pal[v0 * 3 + 2] & 255;
                    if (trns != null && v0 < trns.length) alpha = trns[v0] & 255;
                } else if (channels >= 3) {
                    rgb = v0 << 16 | sample(cur, x * channels + 1, bits) << 8 | sample(cur, x * channels + 2, bits);
                    if (channels == 4) alpha = sample(cur, x * channels + 3, bits);
                } else {
                    if (type == 0 && trns != null && v0 == (trns[1] & 255)) alpha = 0;
                    if (channels == 2) alpha = sample(cur, x * 2 + 1, bits);
                    rgb = v0 * 255 / ((1 << bits) - 1) * 0x10101;
                }
                px[y * w + x] = alpha << 24 | rgb;
            }
            byte[] t = prev;
            prev = cur;
            cur = t;
        }
    }

    private static int sample(byte[] row, int i, int bits) {
        if (bits == 8) return row[i] & 255;
        int bit = i * bits;
        return row[bit >> 3] >> 8 - bits - (bit & 7) & (1 << bits) - 1;
    }

    Png crop(int x0, int y0, int cw, int ch) {
        Png p = new Png(cw, ch);
        for (int y = 0; y < ch; y++) for (int x = 0; x < cw; x++) if (x0 + x < w && y0 + y < h) p.px[y * cw + x] = px[(y0 + y) * w + x0 + x];
        return p;
    }

    boolean blank() {
        for (int c : px) if (c >>> 24 > 20) return false;
        return true;
    }

    /** Cuts away the transparent border. */
    Png trim() {
        int l = w, t = h, r = -1, b = -1;
        for (int i = 0; i < px.length; i++) if (px[i] >>> 24 > 20) {
            l = Math.min(l, i % w);
            r = Math.max(r, i % w);
            t = Math.min(t, i / w);
            b = Math.max(b, i / w);
        }
        return r < 0 ? this : crop(l, t, r - l + 1, b - t + 1);
    }

    Png gray() {
        Png p = new Png(w, h);
        for (int i = 0; i < px.length; i++) {
            int c = px[i], g = ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8;
            p.px[i] = c & 0xFF000000 | g * 0x10101;
        }
        return p;
    }
}
