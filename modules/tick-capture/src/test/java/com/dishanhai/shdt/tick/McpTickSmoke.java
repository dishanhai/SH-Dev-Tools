package com.dishanhai.shdt.tick;
import java.nio.file.*;
import java.io.IOException;
public final class McpTickSmoke {
    public static void main(String[] args) throws Exception {
        Path d=Files.createTempDirectory("shdt-mcp-smoke");
        Path p=d.resolve("snapshot.json");
        try {
            try(var w=new McpTickWindow(d)) {
                long limit=System.nanoTime()+5_000_000_000L;
                while(!Files.isRegularFile(p) && System.nanoTime()<limit) Thread.sleep(10);
                check(Files.readString(p).contains("\"tick_mean_us\":null"));
                w.add(100); w.add(300);
                String s; do { Thread.sleep(10); s=Files.readString(p); } while(!s.contains("\"tick_count\":2") && System.nanoTime()<limit);
                check(s.contains("\"tick_mean_us\":200") && s.contains("\"tick_max_us\":300"));
            }
            check(Files.readString(p).contains("\"state\":\"stopped\""));
            System.out.println("McpTickSmoke passed");
        } finally { Files.deleteIfExists(p); Files.deleteIfExists(d.resolve("publisher.lock")); Files.deleteIfExists(d); }
    }
    private static void check(boolean b) { if(!b) throw new AssertionError(); }
}
