package rml.ingame;

import java.io.File;
import java.lang.instrument.Instrumentation;
import java.util.jar.JarFile;

/**
 * Entry point. Only this class lives in the application class loader; everything else is resolved from the bootstrap
 * loader, so that LWJGL can reach the hooks whichever class loader (launchwrapper, Knot, module layers) defined it.
 */
public final class Agent {
    private Agent() {}

    public static void premain(String args, Instrumentation inst) {
        try {
            File jar = new File(Agent.class.getProtectionDomain().getCodeSource().getLocation().toURI());
            inst.appendToBootstrapClassLoaderSearch(new JarFile(jar));
            Boot.start(args, inst);
        } catch (Throwable t) {
            System.err.println("[rml-ingame] disabled: " + t);
        }
    }
}
