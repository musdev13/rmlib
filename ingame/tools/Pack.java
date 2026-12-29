import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.jar.*;
import java.util.stream.*;
import java.util.zip.*;
import org.objectweb.asm.*;
import org.objectweb.asm.commons.*;

/** Pack CLASSES ASM.jar RES OUT.jar: moves ASM to rml.ingame.asm and writes a jar with fixed order and timestamps. */
public class Pack {
    public static void main(String[] a) throws Exception {
        TreeMap<String, byte[]> out = new TreeMap<>();
        Path classes = Paths.get(a[0]);
        List<Path> files;
        try (Stream<Path> s = Files.walk(classes)) { files = s.filter(Files::isRegularFile).collect(Collectors.toList()); }
        for (Path p : files) add(out, Files.readAllBytes(p));
        try (JarFile asm = new JarFile(a[1])) {
            for (JarEntry e : Collections.list(asm.entries())) {
                String n = e.getName();
                if (!n.startsWith("org/objectweb/asm/") || !n.endsWith(".class")) continue;
                try (InputStream in = asm.getInputStream(e)) {
                    ByteArrayOutputStream b = new ByteArrayOutputStream();
                    byte[] buf = new byte[8192];
                    for (int r; (r = in.read(buf)) > 0; ) b.write(buf, 0, r);
                    add(out, b.toByteArray());
                }
            }
        }
        for (File f : new File(a[2]).listFiles()) out.put("rml/ingame/" + f.getName(), Files.readAllBytes(f.toPath()));
        try (ZipOutputStream z = new ZipOutputStream(new FileOutputStream(a[3]))) {
            put(z, "META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nPremain-Class: rml.ingame.Agent\r\n\r\n".getBytes("UTF-8"));
            for (Map.Entry<String, byte[]> e : out.entrySet()) put(z, e.getKey(), e.getValue());
        }
    }

    private static void add(Map<String, byte[]> out, byte[] cls) {
        ClassReader r = new ClassReader(cls);
        ClassWriter w = new ClassWriter(0);
        r.accept(new ClassRemapper(w, new Remapper(Opcodes.ASM9) {
            @Override public String map(String n) {
                return n.startsWith("org/objectweb/asm/") ? "rml/ingame/asm/" + n.substring(18) : n;
            }
        }), 0);
        out.put(new ClassReader(w.toByteArray()).getClassName() + ".class", w.toByteArray());
    }

    private static void put(ZipOutputStream z, String name, byte[] data) throws IOException {
        ZipEntry e = new ZipEntry(name);
        e.setTimeLocal(java.time.LocalDateTime.of(2000, 1, 1, 0, 0));
        z.putNextEntry(e);
        z.write(data);
        z.closeEntry();
    }
}
