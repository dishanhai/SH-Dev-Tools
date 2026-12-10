package com.dishanhai.shdt.tick;

import com.google.gson.JsonParser;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.atomic.AtomicReference;

public final class CaptureSmoke {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of("build", "reports", "tick-capture");
        Files.createDirectories(dir);
        Path output = Files.createTempDirectory(dir, "smoke-").resolve("ticks.jsonl");
        var failure = new AtomicReference<Exception>();
        var session = new CaptureSession(output, 25, 10, failure::set);
        try {
            session.startTick();
            session.endTick();
            session.startTick();
            // Wait for positive evidence the sampler caught this in-flight tick.
            long until = System.nanoTime() + 5_000_000_000L;
            while ((!Files.isRegularFile(output) || !Files.readString(output).contains("\"kind\":\"stack\""))
                    && System.nanoTime() < until) {
                Thread.sleep(20);
            }
            session.endTick();
            session.stop("test");
        } finally {
            session.stop("test");
            session.join(6_000);
        }
        if (!session.done() || failure.get() != null) throw new AssertionError("capture worker failed", failure.get());
        int ticks = 0, samples = 0;
        var lines = Files.readAllLines(output);
        for (String line : lines) {
            var entry = JsonParser.parseString(line).getAsJsonObject();
            switch (entry.get("kind").getAsString()) {
                case "tick" -> {
                    ticks++;
                    if (entry.get("seq").getAsLong() == 2 && entry.get("elapsed_us").getAsLong() < 25_000)
                        throw new AssertionError("slow tick timing lost");
                }
                case "stack" -> {
                    samples++;
                    if (entry.get("seq").getAsLong() != 2
                            || !entry.get("stack").toString().contains("CaptureSmoke.main"))
                        throw new AssertionError("sample attributed to wrong tick or thread");
                }
                case "end" -> {
                    if (entry.get("dropped").getAsLong() != 0) throw new AssertionError("unexpected record loss");
                }
                default -> {}
            }
        }
        if (ticks != 2 || samples < 1 || samples > 8
                || !lines.get(lines.size() - 1).contains("\"kind\":\"end\""))
            throw new AssertionError("incomplete smoke capture");
        System.out.println("Verified server-thread stall sampling: " + output.toAbsolutePath());
    }
}
