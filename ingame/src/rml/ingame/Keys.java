package rml.ingame;

/** Key codes per backend, in the order LWJGL2, GLFW, SDL scancode. */
final class Keys {
    static final int LWJGL2 = 0, GLFW = 1, SDL = 2;
    static final int[] ESC = {1, 256, 41}, BACK = {14, 259, 42};
    static final int[][] CTRL = {{29, 157}, {341, 345}, {224, 228}};
    /** The key "1"; "2" to "4" follow it. */
    static final int[] ONE = {2, 49, 30};
    static final int MOUSE = 1000;
    static volatile int[] hotkey = {54, 344, 229};

    private Keys() {}

    static void setHotkey(String name) {
        switch (name.toLowerCase(java.util.Locale.ROOT)) {
            case "rshift": hotkey = new int[] {54, 344, 229}; break;
            case "rctrl": hotkey = new int[] {157, 345, 228}; break;
            case "ralt": hotkey = new int[] {184, 346, 230}; break;
            case "insert": hotkey = new int[] {210, 260, 73}; break;
            case "home": hotkey = new int[] {199, 268, 74}; break;
            case "end": hotkey = new int[] {207, 269, 77}; break;
            case "pageup": hotkey = new int[] {201, 266, 75}; break;
            case "pagedown": hotkey = new int[] {209, 267, 78}; break;
            case "f6": hotkey = new int[] {64, 295, 63}; break;
            case "f7": hotkey = new int[] {65, 296, 64}; break;
            case "f8": hotkey = new int[] {66, 297, 65}; break;
            case "f9": hotkey = new int[] {67, 298, 66}; break;
            case "f10": hotkey = new int[] {68, 299, 67}; break;
            default: System.err.println("[rml-ingame] unknown hotkey " + name + ", using rshift");
        }
    }
}
