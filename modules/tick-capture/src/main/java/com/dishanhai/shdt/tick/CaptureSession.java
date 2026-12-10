package com.dishanhai.shdt.tick;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;

import java.io.BufferedWriter;
import java.io.IOException;
import java.lang.management.ManagementFactory;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.locks.LockSupport;
import java.util.function.Consumer;

/** All disk writes and thread stack sampling run off the server tick thread. */
final class CaptureSession {
    private static final long POLL_NS = 10_000_000L;
    private static final long SAMPLE_NS = 25_000_000L;
    private static final int SAMPLES_PER_TICK = 8;
    private final ArrayBlockingQueue<Timing> timings = new ArrayBlockingQueue<>(4096);
    private final Path output;
    private final long thresholdUs, deadlineNs;
    private final Thread worker;
    private final Consumer<Exception> onFailure;
    private volatile Running active;
    private volatile String stopReason;
    private volatile boolean done;
    private long seq, dropped;

    private record Running(long seq, long wallMs, long startedNs, long threadId) {}
    private record Timing(Running tick, long elapsedUs) {}

    CaptureSession(Path output, int thresholdMs, int seconds, Consumer<Exception> onFailure) {
        this.output = output;
        this.thresholdUs = thresholdMs * 1000L;
        this.deadlineNs = System.nanoTime() + seconds * 1_000_000_000L;
        this.onFailure = onFailure;
        worker = new Thread(this::writeCapture, "SHDT Tick Capture");
        worker.setDaemon(true);
        worker.start();
    }

    synchronized void startTick() {
        if (stopReason == null)
            active = new Running(++seq, System.currentTimeMillis(), System.nanoTime(), Thread.currentThread().getId());
    }

    synchronized void endTick() {
        var tick = active;
        active = null;
        if (tick == null || stopReason != null) return;
        if (!timings.offer(new Timing(tick, elapsed(tick)))) dropped++;
    }

    synchronized void stop(String reason) {
        if (stopReason == null) stopReason = reason;
        active = null;
        LockSupport.unpark(worker);
    }

    Path output() { return output; }
    boolean done() { return done; }

    void join(long timeoutMillis) throws InterruptedException { worker.join(timeoutMillis); }

    private void writeCapture() {
        try {
            Files.createDirectories(output.toAbsolutePath().getParent());
            try (var out = Files.newBufferedWriter(output, StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)) {
                var header = record("header");
                header.addProperty("version", 1);
                header.addProperty("threshold_us", thresholdUs);
                header.addProperty("budget_us", 50_000);
                line(out, header);
                out.flush();
                var threads = ManagementFactory.getThreadMXBean();
                long sampledSeq = -1, lastSample = 0;
                int sampleCount = 0;
                for (;;) {
                    // Take the stop flag before draining, so no producer can
                    // enqueue a completed tick behind the final drain.
                    String reason = stopReason;
                    if (reason == null && System.nanoTime() - deadlineNs >= 0) {
                        stop("timeout");
                        reason = stopReason;
                    }
                    for (Timing timing; (timing = timings.poll()) != null;) {
                        var entry = tickRecord("tick", timing.tick(), timing.elapsedUs());
                        line(out, entry);
                    }
                    if (reason != null) {
                        var footer = record("end");
                        footer.addProperty("reason", reason);
                        footer.addProperty("dropped", dropped);
                        line(out, footer);
                        break;
                    }
                    Running tick = active;
                    if (tick != null) {
                        if (tick.seq() != sampledSeq) {
                            sampledSeq = tick.seq();
                            sampleCount = 0;
                        }
                        long now = System.nanoTime();
                        long ageUs = (now - tick.startedNs()) / 1_000;
                        if (ageUs >= thresholdUs && sampleCount < SAMPLES_PER_TICK
                                && (sampleCount == 0 || now - lastSample >= SAMPLE_NS)) {
                            var info = threads.getThreadInfo(tick.threadId(), 48);
                            if (info != null && active == tick) {
                                var entry = tickRecord("stack", tick, ageUs);
                                entry.addProperty("state", info.getThreadState().name());
                                var stack = new JsonArray();
                                for (var frame : info.getStackTrace()) stack.add(frame.toString());
                                entry.add("stack", stack);
                                line(out, entry);
                                sampleCount++;
                                lastSample = now;
                            }
                        }
                    }
                    out.flush();
                    LockSupport.parkNanos(POLL_NS);
                }
            }
        } catch (IOException | RuntimeException failure) {
            stop("error");
            onFailure.accept(failure);
        } finally {
            done = true;
        }
    }

    private static long elapsed(Running tick) {
        return (System.nanoTime() - tick.startedNs()) / 1_000;
    }

    private static JsonObject record(String kind) {
        var item = new JsonObject();
        item.addProperty("kind", kind);
        return item;
    }

    private static JsonObject tickRecord(String kind, Running tick, long elapsedUs) {
        var item = record(kind);
        item.addProperty("seq", tick.seq());
        item.addProperty("wall_ms", tick.wallMs());
        item.addProperty("elapsed_us", elapsedUs);
        return item;
    }

    private static void line(BufferedWriter out, JsonObject entry) throws IOException {
        out.write(entry.toString());
        out.newLine();
    }
}
