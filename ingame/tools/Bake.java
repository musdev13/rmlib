import java.awt.*;
import java.awt.font.*;
import java.awt.image.BufferedImage;
import java.io.*;
import java.util.zip.GZIPOutputStream;

/** Bakes res/font.bin: java tools/Bake.java FONT.ttf SIZE OUT. Rerun only to change the font; the result is committed. */
public class Bake {
    public static void main(String[] a) throws Exception {
        System.setProperty("java.awt.headless", "true");
        Font font = Font.createFont(Font.TRUETYPE_FONT, new File(a[0])).deriveFont(Float.parseFloat(a[1]));
        StringBuilder set = new StringBuilder();
        for (char c = 32; c < 127; c++) set.append(c);
        for (char c = 0xA0; c < 0x100; c++) set.append(c);
        for (char c = 0x400; c < 0x460; c++) set.append(c);
        set.append("ҐґІ–—‘’“”„…№•→←✓€₴₽".replace("І", ""));
        int w = 512, h = 256, x = 4, y = 0;
        BufferedImage img = new BufferedImage(w, h, BufferedImage.TYPE_BYTE_GRAY);
        Graphics2D g = img.createGraphics();
        g.setFont(font);
        g.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING, RenderingHints.VALUE_TEXT_ANTIALIAS_ON);
        g.setColor(Color.WHITE);
        g.fillRect(0, 0, 3, 3);
        FontMetrics m = g.getFontMetrics();
        int line = m.getAscent() + m.getDescent(), n = 0;
        ByteArrayOutputStream glyphs = new ByteArrayOutputStream();
        DataOutputStream d = new DataOutputStream(glyphs);
        for (char c : set.toString().toCharArray()) {
            if (!font.canDisplay(c)) continue;
            Rectangle r = font.createGlyphVector(g.getFontRenderContext(), "" + c).getPixelBounds(null, 0, 0);
            int gw = r.width + 2;
            if (x + gw > w) { x = 0; y += line + 1; }
            if (y + line > h) throw new Exception("atlas full");
            g.drawString("" + c, x + 1 - r.x, y + m.getAscent());
            for (int v : new int[] {c, x, y, gw, line, r.x - 1, 0, m.charWidth(c)}) d.writeShort(v);
            x += gw + 1;
            n++;
        }
        try (DataOutputStream o = new DataOutputStream(new GZIPOutputStream(new FileOutputStream(a[2])))) {
            for (int v : new int[] {w, h, line, n}) o.writeShort(v);
            glyphs.writeTo(o);
            byte[] px = new byte[w * h];
            img.getRaster().getDataElements(0, 0, w, h, px);
            o.write(px);
        }
        System.out.println(n + " glyphs, line " + line + ", rows used " + (y + line));
    }
}
