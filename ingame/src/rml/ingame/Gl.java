package rml.ingame;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.IntBuffer;

/** Draws the window over the finished frame and puts every piece of GL state it touched back. */
final class Gl {
    private static final String G11 = "opengl.GL11", G13 = "opengl.GL13", G14 = "opengl.GL14", G15 = "opengl.GL15",
            G20 = "opengl.GL20", G30 = "opengl.GL30", G33 = "opengl.GL33";
    private static final int TEX = 0xDE1, BLEND = 0xBE2, ARRAY = 0x8892, UNPACK = 0x88EC;
    private static final int[] PIXEL_STORE = {0xCF0, 0xCF1, 0xCF2, 0xCF3, 0xCF4, 0xCF5};
    /** Cull, depth test, stencil, scissor, logic op, primitive restart, framebuffer sRGB. */
    private static final int[] OFF = {0xB44, 0xB71, 0xB90, 0xC11, 0xBF2, 0x8F9D, 0x8DB9};
    private static int version, texture, program, vao, vbo;
    private static boolean core, checked;

    private Gl() {}

    static void draw(Ui ui, int w, int h) throws Throwable {
        if (w <= 0 || h <= 0) return;
        if (ui.art == null) ui.art = new Art();
        if (version == 0) {
            String[] v = ((String) Lw.call(G11, "glGetString", 0x1F02)).split("[ .]");
            version = Integer.parseInt(v[0]) * 10 + Integer.parseInt(v[1]);
            core = version >= 32 && (get(0x9126) & 1) != 0;
            Hooks.debug("GL " + version + (core ? " core" : " fixed function"));
        }
        // On the first frame keep the game's own errors apart from ours.
        if (!checked) while (Lw.num(G11, "glGetError") != 0) { }
        ByteBuffer data = ui.build(w, h);
        if (core) core(ui, data, w, h);
        else fixed(ui, data, w, h);
        if (!checked) {
            checked = true;
            int e = Lw.num(G11, "glGetError");
            if (e != 0) throw new IllegalStateException("GL error 0x" + Integer.toHexString(e));
            Hooks.debug("first frame drawn " + w + "x" + h);
        }
    }

    private static int get(int name) throws Throwable { return Lw.num(G11, "glGetInteger", name); }
    private static void able(int cap, boolean on) throws Throwable { Lw.call(G11, on ? "glEnable" : "glDisable", cap); }

    /** Binds the atlas on the active unit, creating it when the context is new and adding what was drawn since. */
    private static void bindTexture(Ui ui) throws Throwable {
        boolean fresh = texture == 0 || !Lw.is(G11, "glIsTexture", texture);
        if (fresh) texture = Lw.num(G11, "glGenTextures");
        Lw.call(G11, "glBindTexture", TEX, texture);
        if (!fresh && ui.art.dirty.isEmpty()) return;
        int pbo = version >= 21 ? get(0x88EF) : 0;
        if (pbo != 0) Lw.call(G15, "glBindBuffer", UNPACK, 0);
        int[] old = new int[PIXEL_STORE.length];
        for (int i = 0; i < old.length; i++) {
            old[i] = get(PIXEL_STORE[i]);
            Lw.call(G11, "glPixelStorei", PIXEL_STORE[i], i == 5 ? 4 : 0);
        }
        if (fresh) {
            Lw.call(G11, "glTexParameteri", TEX, 0x2800, 0x2600);
            Lw.call(G11, "glTexParameteri", TEX, 0x2801, 0x2600);
            Lw.call(G11, "glTexImage2D", TEX, 0, 0x8058, Art.SIZE, Art.SIZE, 0, 0x1908, 0x1401, ui.art.rgba());
        }
        for (int cell : ui.art.dirty) {
            int[] a = Art.area(cell);
            Lw.call(G11, "glTexSubImage2D", TEX, 0, a[0], a[1], a[2], a[3], 0x1908, 0x1401, ui.art.rgba(a));
        }
        ui.art.dirty.clear();
        for (int i = 0; i < old.length; i++) Lw.call(G11, "glPixelStorei", PIXEL_STORE[i], old[i]);
        if (pbo != 0) Lw.call(G15, "glBindBuffer", UNPACK, pbo);
    }

    private static void fixed(Ui ui, ByteBuffer data, int w, int h) throws Throwable {
        int prog = version >= 20 ? get(0x8B8D) : 0;
        int draw = version >= 30 ? get(0x8CA6) : 0, read = version >= 30 ? get(0x8CAA) : 0;
        int array = version >= 30 ? get(0x85B5) : 0;
        int buffer = version >= 15 ? get(0x8894) : 0;
        Lw.call(G11, "glPushAttrib", 0xFFFFF);
        Lw.call(G11, "glPushClientAttrib", -1);
        try {
            if (prog != 0) Lw.call(G20, "glUseProgram", 0);
            if (draw != 0 || read != 0) Lw.call(G30, "glBindFramebuffer", 0x8D40, 0);
            if (array != 0) Lw.call(G30, "glBindVertexArray", 0);
            if (buffer != 0) Lw.call(G15, "glBindBuffer", ARRAY, 0);
            if (version >= 13) {
                for (int i = Math.min(8, get(0x84E2)) - 1; i >= 0; i--) {
                    Lw.call(G13, "glActiveTexture", 0x84C0 + i);
                    able(TEX, i == 0);
                    Lw.call(G13, "glClientActiveTexture", 0x84C0 + i);
                    Lw.call(G11, "glDisableClientState", 0x8078);
                }
            } else {
                able(TEX, true);
            }
            for (int m : new int[] {0x1702, 0x1701, 0x1700}) {
                Lw.call(G11, "glMatrixMode", m);
                Lw.call(G11, "glPushMatrix");
                Lw.call(G11, "glLoadIdentity");
            }
            // Lighting, fog, alpha test, colour material, then the common ones.
            for (int c : new int[] {0xB50, 0xB60, 0xBC0, 0xB57, 0xB44, 0xB71, 0xB90, 0xC11, 0xBF2}) able(c, false);
            able(BLEND, true);
            Lw.call(G11, "glBlendFunc", 0x302, 0x303);
            if (version >= 14) Lw.call(G14, "glBlendEquation", 0x8006);
            Lw.call(G11, "glColorMask", true, true, true, true);
            Lw.call(G11, "glPolygonMode", 0x408, 0x1B02);
            Lw.call(G11, "glViewport", 0, 0, w, h);
            Lw.call(G11, "glTexEnvi", 0x2300, 0x2200, 0x2100);
            bindTexture(ui);
            Lw.call(G11, "glInterleavedArrays", 0x2A29, Ui.STRIDE, data);
            Lw.call(G11, "glDrawArrays", 4, 0, data.remaining() / Ui.STRIDE);
            for (int m : new int[] {0x1702, 0x1701, 0x1700}) {
                Lw.call(G11, "glMatrixMode", m);
                Lw.call(G11, "glPopMatrix");
            }
        } finally {
            Lw.call(G11, "glPopClientAttrib");
            Lw.call(G11, "glPopAttrib");
            if (buffer != 0) Lw.call(G15, "glBindBuffer", ARRAY, buffer);
            if (array != 0) Lw.call(G30, "glBindVertexArray", array);
            if (draw != 0) Lw.call(G30, "glBindFramebuffer", 0x8CA9, draw);
            if (read != 0) Lw.call(G30, "glBindFramebuffer", 0x8CA8, read);
            if (prog != 0) Lw.call(G20, "glUseProgram", prog);
        }
    }

    private static void core(Ui ui, ByteBuffer data, int w, int h) throws Throwable {
        IntBuffer view = ints(), poly = ints();
        ByteBuffer mask = ByteBuffer.allocateDirect(16);
        Lw.call(G11, "glGetIntegerv", 0xBA2, view);
        Lw.call(G11, "glGetIntegerv", 0xB40, poly);
        Lw.call(G11, "glGetBooleanv", 0xC23, mask);
        int prog = get(0x8B8D), array = get(0x85B5), buffer = get(0x8894), draw = get(0x8CA6), read = get(0x8CAA), unit = get(0x84E0);
        int srcRgb = get(0x80C9), dstRgb = get(0x80C8), srcA = get(0x80CB), dstA = get(0x80CA), eqRgb = get(0x8009), eqA = get(0x883D);
        boolean blend = Lw.is(G11, "glIsEnabled", BLEND);
        boolean[] off = new boolean[OFF.length];
        for (int i = 0; i < off.length; i++) if (off[i] = Lw.is(G11, "glIsEnabled", OFF[i])) able(OFF[i], false);
        Lw.call(G13, "glActiveTexture", 0x84C0);
        int tex = get(0x8069), sampler = version >= 33 ? get(0x8919) : 0;
        try {
            Lw.call(G30, "glBindFramebuffer", 0x8D40, 0);
            if (sampler != 0) Lw.call(G33, "glBindSampler", 0, 0);
            bindTexture(ui);
            if (program == 0) program = program();
            Lw.call(G20, "glUseProgram", program);
            if (vao == 0) {
                vao = Lw.num(G30, "glGenVertexArrays");
                vbo = Lw.num(G15, "glGenBuffers");
            }
            Lw.call(G30, "glBindVertexArray", vao);
            Lw.call(G15, "glBindBuffer", ARRAY, vbo);
            Lw.call(G15, "glBufferData", ARRAY, data, 0x88E0);
            attribute(0, 2, 0x1406, false, 0);
            attribute(1, 4, 0x1401, true, 8);
            attribute(2, 3, 0x1406, false, 12);
            able(BLEND, true);
            Lw.call(G14, "glBlendFuncSeparate", 0x302, 0x303, 1, 0x303);
            Lw.call(G20, "glBlendEquationSeparate", 0x8006, 0x8006);
            Lw.call(G11, "glColorMask", true, true, true, true);
            Lw.call(G11, "glPolygonMode", 0x408, 0x1B02);
            Lw.call(G11, "glViewport", 0, 0, w, h);
            Lw.call(G11, "glDrawArrays", 4, 0, data.remaining() / Ui.STRIDE);
        } finally {
            Lw.call(G11, "glViewport", view.get(0), view.get(1), view.get(2), view.get(3));
            Lw.call(G11, "glPolygonMode", 0x408, poly.get(0));
            Lw.call(G11, "glColorMask", mask.get(0) != 0, mask.get(1) != 0, mask.get(2) != 0, mask.get(3) != 0);
            Lw.call(G20, "glBlendEquationSeparate", eqRgb, eqA);
            Lw.call(G14, "glBlendFuncSeparate", srcRgb, dstRgb, srcA, dstA);
            able(BLEND, blend);
            for (int i = 0; i < off.length; i++) if (off[i]) able(OFF[i], true);
            Lw.call(G30, "glBindVertexArray", array);
            Lw.call(G15, "glBindBuffer", ARRAY, buffer);
            Lw.call(G20, "glUseProgram", prog);
            Lw.call(G11, "glBindTexture", TEX, tex);
            if (sampler != 0) Lw.call(G33, "glBindSampler", 0, sampler);
            Lw.call(G13, "glActiveTexture", unit);
            Lw.call(G30, "glBindFramebuffer", 0x8CA9, draw);
            Lw.call(G30, "glBindFramebuffer", 0x8CA8, read);
        }
    }

    private static IntBuffer ints() {
        return ByteBuffer.allocateDirect(64).order(ByteOrder.nativeOrder()).asIntBuffer();
    }

    private static void attribute(int i, int size, int type, boolean norm, long offset) throws Throwable {
        Lw.call(G20, "glEnableVertexAttribArray", i);
        Lw.call(G20, "glVertexAttribPointer", i, size, type, norm, Ui.STRIDE, offset);
    }

    private static int program() throws Throwable {
        int p = Lw.num(G20, "glCreateProgram");
        shader(p, 0x8B31, "#version 150\nin vec2 uv;in vec4 col;in vec3 pos;out vec2 t;out vec4 c;void main(){t=uv;c=col;gl_Position=vec4(pos,1.0);}");
        shader(p, 0x8B30, "#version 150\nuniform sampler2D s;in vec2 t;in vec4 c;out vec4 o;void main(){o=c*texture(s,t);}");
        String[] in = {"uv", "col", "pos"};
        for (int i = 0; i < 3; i++) Lw.call(G20, "glBindAttribLocation", p, i, in[i]);
        Lw.call(G20, "glLinkProgram", p);
        if (Lw.num(G20, "glGetProgrami", p, 0x8B82) == 0) throw new IllegalStateException("link: " + Lw.call(G20, "glGetProgramInfoLog", p));
        return p;
    }

    private static void shader(int p, int type, String src) throws Throwable {
        int s = Lw.num(G20, "glCreateShader", type);
        Lw.call(G20, "glShaderSource", s, src);
        Lw.call(G20, "glCompileShader", s);
        if (Lw.num(G20, "glGetShaderi", s, 0x8B81) == 0) throw new IllegalStateException("shader: " + Lw.call(G20, "glGetShaderInfoLog", s));
        Lw.call(G20, "glAttachShader", p, s);
        Lw.call(G20, "glDeleteShader", s);
    }
}
