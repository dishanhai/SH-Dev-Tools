package com.dishanhai.shdt.tick;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.file.Path;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

/** Drives the unmodified publisher in a private directory. Not a Minecraft server. */
public final class McpPublisherAcceptanceFixture {
    public static void main(String[] args) throws Exception {
        if (args.length != 1) throw new IllegalArgumentException("private fixture directory required");
        var ticking = new AtomicBoolean(true);
        var samples = Executors.newSingleThreadScheduledExecutor();
        try (var w = new McpTickWindow(Path.of(args[0]));
             var commands = new BufferedReader(new InputStreamReader(System.in))) {
            samples.scheduleAtFixedRate(() -> {
                if (ticking.get()) {
                    w.add(100);
                    w.add(300);
                }
            }, 0, 100, TimeUnit.MILLISECONDS);
            System.out.println("FIXTURE_READY");
            for (String op; (op = commands.readLine()) != null; ) {
                if (op.equals("pause")) ticking.set(false);
                else if (op.equals("resume")) ticking.set(true);
                else if (op.equals("stop")) break;
                else throw new IllegalArgumentException("unknown fixture input");
                System.out.println("FIXTURE_" + op);
            }
            ticking.set(false);
            samples.shutdown();
            if (!samples.awaitTermination(1, TimeUnit.SECONDS)) throw new IllegalStateException("fixture sampler still running");
        } finally {
            samples.shutdownNow();
        }
    }
}
