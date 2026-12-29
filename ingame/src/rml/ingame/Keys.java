package rml.ingame;

/** Key codes per backend, in the order LWJGL2, GLFW, SDL scancode. */
final class Keys {
    static final int LWJGL2 = 0, GLFW = 1, SDL = 2;
    static final int[] ESC = {1, 256, 41};
    static final int[][] CTRL = {{29, 157}, {341, 345}, {224, 228}};
    /** The key "1"; "2" to "4" follow it. */
    static final int[] ONE = {2, 49, 30};
    static final int MOUSE = 1000;
    static final int[][] SHIFT = {{42, 54}, {340, 344}, {225, 229}};

    static final int[][] ALT = {{56, 184}, {342, 346}, {226, 230}};

    /** What editing keys mean, whatever the backend calls them: indexes into {@link #EDIT}. */
    static final int LEFT = 0, RIGHT = 1, UP = 2, DOWN = 3, HOME = 4, END = 5, PAGE_UP = 6, PAGE_DOWN = 7, BACKSPACE = 8, DELETE = 9, ENTER = 10, TAB = 11,
            A = 12, C = 13, V = 14, X = 15, Z = 16, S = 17, Y = 18, F = 19, F2 = 20;
    private static final int[][] EDIT = {
        {203, 205, 200, 208, 199, 207, 201, 209, 14, 211, 28, 15, 30, 46, 47, 45, 44, 31, 21, 33, 60},
        {263, 262, 265, 264, 268, 269, 266, 267, 259, 261, 257, 258, 65, 67, 86, 88, 90, 83, 89, 70, 291},
        {80, 79, 82, 81, 74, 77, 75, 78, 42, 76, 40, 43, 4, 6, 25, 27, 29, 22, 28, 9, 59}};

    /** The meaning of a key, or -1. */
    static int edit(int kind, int id) {
        for (int i = 0; i < EDIT[kind].length; i++) if (EDIT[kind][i] == id) return i;
        return -1;
    }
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
