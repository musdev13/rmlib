package rml.ingame;

import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

/**
 * Patches LWJGL only. Three shapes of patch:
 * ENTER: call a hook with the method's arguments on entry; a non-void hook replaces the last argument.
 * RESULT: pass the return value (after the arguments, if ARGS) through a hook.
 * CALLBACK: guard the call of invoke() in a GLFW callback interface; the hook returns true to swallow the event.
 */
final class Transformer implements ClassFileTransformer, Opcodes {
    private static final int ENTER = 0, RESULT = 1, RESULT_ARGS = 2, CALLBACK = 3;
    private static final String HOOKS = "rml/ingame/Hooks";
    /** class -> method+descriptor -> {kind, hook name} */
    private static final Map<String, Map<String, Object[]>> PATCHES = new HashMap<>();

    private static void add(String cls, String method, int kind, String hook) {
        PATCHES.computeIfAbsent(cls, k -> new HashMap<>()).put(method, new Object[] {kind, hook});
    }

    static {
        String d = "org/lwjgl/opengl/Display", k = "org/lwjgl/input/Keyboard", m = "org/lwjgl/input/Mouse";
        add(d, "swapBuffers()V", ENTER, "swap2");
        add(k, "next()Z", RESULT, "keyNext");
        add(k, "isKeyDown(I)Z", RESULT, "down");
        add(m, "next()Z", RESULT, "mouseNext");
        add(m, "isButtonDown(I)Z", RESULT, "down");
        add(m, "getDX()I", RESULT, "delta");
        add(m, "getDY()I", RESULT, "delta");
        add(m, "getDWheel()I", RESULT, "delta");
        add(m, "getX()I", RESULT, "mouseX");
        add(m, "getY()I", RESULT, "mouseY");
        add(m, "isGrabbed()Z", RESULT, "isGrabbed");
        add(m, "setGrabbed(Z)V", ENTER, "setGrabbed");

        String g = "org/lwjgl/glfw/GLFW";
        add(g, "glfwSwapBuffers(J)V", ENTER, "swap3");
        add(g, "glfwGetKey(JI)I", RESULT, "delta");
        add(g, "glfwGetMouseButton(JI)I", RESULT, "delta");
        add(g, "glfwSetInputMode(JII)V", ENTER, "setInputMode");
        add(g, "glfwGetInputMode(JI)I", RESULT_ARGS, "getInputMode");
        add(g, "glfwSetCursorPos(JDD)V", ENTER, "setCursorPos");
        String s = "org/lwjgl/sdl/SDL";
        add(s + "Video", "SDL_GL_SwapWindow(J)Z", ENTER, "swapSdl");
        add(s + "Events", "SDL_PollEvent(Lorg/lwjgl/sdl/SDL_Event;)Z", RESULT_ARGS, "sdlNext");
        add(s + "Mouse", "SDL_SetWindowRelativeMouseMode(JZ)Z", ENTER, "setRelative");

        add(g + "KeyCallbackI", "invoke(JIIII)V", CALLBACK, "key");
        add(g + "CharCallbackI", "invoke(JI)V", CALLBACK, "chr");
        add(g + "CharModsCallbackI", "invoke(JII)V", CALLBACK, "chrMods");
        add(g + "MouseButtonCallbackI", "invoke(JIII)V", CALLBACK, "button");
        add(g + "ScrollCallbackI", "invoke(JDD)V", CALLBACK, "scroll");
        add(g + "CursorPosCallbackI", "invoke(JDD)V", CALLBACK, "cursor");
    }

    @Override
    public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] bytes) {
        if (name == null || !name.startsWith("org/lwjgl/")) return null;
        Map<String, Object[]> patches = PATCHES.get(name);
        if (patches == null || Hooks.dead) return null;
        // A call into a class that the loader cannot see would end the game
        if (!sees(loader)) return null;
        try {
            Hooks.lwjgl = loader;
            byte[] out = patch(name, bytes, patches);
            Hooks.debug("patched " + name + " in " + loader);
            return out;
        } catch (Throwable t) {
            Hooks.fail("patching " + name, t);
            return null;
        }
    }

    private static boolean sees(ClassLoader loader) {
        try {
            Class.forName("rml.ingame.Hooks", false, loader);
            return true;
        } catch (Throwable t) {
            Hooks.fail("this mod loader hides the menu from the game", t);
            return false;
        }
    }

    private static byte[] patch(final String cls, byte[] in, final Map<String, Object[]> patches) {
        final Set<String> left = new HashSet<>(patches.keySet());
        final boolean callbacks = cls.endsWith("CallbackI");
        ClassReader r = new ClassReader(in);
        // Only the callback interfaces get a new branch, and their methods are straight-line code.
        ClassWriter w = new ClassWriter(callbacks ? ClassWriter.COMPUTE_FRAMES : ClassWriter.COMPUTE_MAXS) {
            @Override protected String getCommonSuperClass(String a, String b) { return "java/lang/Object"; }
        };
        r.accept(new ClassVisitor(ASM9, w) {
            @Override
            public MethodVisitor visitMethod(int access, String name, final String desc, String sig, String[] ex) {
                MethodVisitor mv = super.visitMethod(access, name, desc, sig, ex);
                if (callbacks) return (access & ACC_ABSTRACT) != 0 ? mv : new Callback(mv, access, desc, cls, patches, left);
                final Object[] p = patches.get(name + desc);
                if (p == null) return mv;
                left.remove(name + desc);
                final Type[] args = Type.getArgumentTypes(desc);
                final int kind = (Integer) p[0];
                final String hook = (String) p[1];
                return new MethodVisitor(ASM9, mv) {
                    private int loadArgs() {
                        int slot = 0, last = 0;
                        for (Type t : args) {
                            super.visitVarInsn(t.getOpcode(ILOAD), last = slot);
                            slot += t.getSize();
                        }
                        return last;
                    }

                    @Override public void visitCode() {
                        super.visitCode();
                        if (kind != ENTER) return;
                        int last = loadArgs();
                        boolean replace = hook.startsWith("set") && !hook.equals("setCursorPos");
                        Type ret = replace ? args[args.length - 1] : Type.VOID_TYPE;
                        super.visitMethodInsn(INVOKESTATIC, HOOKS, hook, Type.getMethodDescriptor(ret, args), false);
                        if (replace) super.visitVarInsn(ret.getOpcode(ISTORE), last);
                    }

                    @Override public void visitInsn(int op) {
                        if (kind != ENTER && op == IRETURN) {
                            String t = Type.getReturnType(desc).getDescriptor();
                            String a = "";
                            if (kind == RESULT_ARGS) {
                                loadArgs();
                                // The bootstrap loader cannot see LWJGL's own types.
                                a = desc.substring(1, desc.indexOf(')')).replaceAll("L[^;]+;", "Ljava/lang/Object;");
                            }
                            super.visitMethodInsn(INVOKESTATIC, HOOKS, hook, "(" + t + a + ")" + t, false);
                        }
                        super.visitInsn(op);
                    }
                };
            }
        }, callbacks ? ClassReader.SKIP_FRAMES : 0);
        if (!left.isEmpty()) throw new IllegalStateException("not found: " + left);
        return w.toByteArray();
    }

    private static final class Callback extends MethodVisitor {
        private final String cls;
        private final Map<String, Object[]> patches;
        private final Set<String> left;
        private int next;

        Callback(MethodVisitor mv, int access, String desc, String cls, Map<String, Object[]> patches, Set<String> left) {
            super(ASM9, mv);
            this.cls = cls;
            this.patches = patches;
            this.left = left;
            next = (Type.getArgumentsAndReturnSizes(desc) >> 2) + 8;
        }

        @Override
        public void visitMethodInsn(int op, String owner, String name, String desc, boolean itf) {
            Object[] p = op == INVOKEINTERFACE && owner.equals(cls) ? patches.get(name + desc) : null;
            if (p == null) {
                super.visitMethodInsn(op, owner, name, desc, itf);
                return;
            }
            left.remove(name + desc);
            Type[] t = Type.getArgumentTypes(desc);
            int[] slot = new int[t.length];
            for (int i = t.length - 1; i >= 0; i--) {
                slot[i] = next;
                next += t[i].getSize();
                super.visitVarInsn(t[i].getOpcode(ISTORE), slot[i]);
            }
            int self = next++;
            super.visitVarInsn(ASTORE, self);
            Label pass = new Label();
            super.visitVarInsn(ALOAD, self);
            for (int i = 0; i < t.length; i++) super.visitVarInsn(t[i].getOpcode(ILOAD), slot[i]);
            super.visitMethodInsn(INVOKESTATIC, HOOKS, (String) p[1], "(Ljava/lang/Object;" + desc.substring(1, desc.indexOf(')')) + ")Z", false);
            super.visitJumpInsn(IFEQ, pass);
            super.visitInsn(RETURN);
            super.visitLabel(pass);
            super.visitVarInsn(ALOAD, self);
            for (int i = 0; i < t.length; i++) super.visitVarInsn(t[i].getOpcode(ILOAD), slot[i]);
            super.visitMethodInsn(op, owner, name, desc, itf);
        }
    }
}
