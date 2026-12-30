package rml.ingame;

import java.lang.instrument.Instrumentation;

public final class Boot {
    private Boot() {}

    /** Agent options: comma separated {@code hotkey=NAME} and {@code debug}. */
    public static void start(String args, Instrumentation inst) {
        for (String a : (args == null ? "" : args).split(",")) {
            if (a.equals("debug")) Hooks.debug = true;
            if (a.startsWith("hotkey=")) Keys.setHotkey(a.substring(7));
        }
        Live.inst = inst;
        inst.addTransformer(new Transformer());
        Hooks.debug("agent ready, loader " + Hooks.class.getClassLoader());
    }
}
