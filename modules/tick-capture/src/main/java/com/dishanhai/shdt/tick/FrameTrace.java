package com.dishanhai.shdt.tick;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;

/** Fixed-size recording buffer. No allocation or file I/O between render events. */
final class FrameTrace {
    private final long[] start;
    private final long[] interval;
    private final long[] render;
    private final long[] frames;
    private final long clockStart;
    private final long unixStartMs;
    private long last, id;
    private int size;
    private boolean contiguous, open;

    FrameTrace(int capacity, long clockStart, long unixStartMs) {
        start = new long[capacity];
        interval = new long[capacity];
        render = new long[capacity];
        frames = new long[capacity];
        this.clockStart = clockStart;
        this.unixStartMs = unixStartMs;
    }

    void start(long now) {
        if (size == start.length) return;
        long delta = now - last;
        start[size] = now;
        interval[size] = contiguous && delta > 0 ? delta : 0;
        frames[size] = ++id;
        last = now;
        contiguous = true;
        open = true;
    }

    void gap() {
        if (!contiguous) return;
        contiguous = false;
        open = false;
        id++;
    }

    void end(long now) {
        if (!open) return;
        render[size] = Math.max(0, now - start[size]);
        size++;
        open = false;
    }

    int size() { return size; }
    boolean full() { return size == start.length; }

    void write(Path path) throws IOException {
        Files.createDirectories(path.toAbsolutePath().getParent());
        try (var out = Files.newBufferedWriter(path, StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)) {
            out.write("scene,frame,stage,cpu_ns,gpu_ns,elapsed_ns,capture_start_unix_ms\n");
            for (int i = 0; i < size; ++i) {
                String prefix = "client," + frames[i] + ",";
                String suffix = ",-1," + (start[i] - clockStart) + "," + unixStartMs + "\n";
                if (interval[i] > 0) out.write(prefix + "FrameStartInterval," + interval[i] + suffix);
                out.write(prefix + "RenderTick," + render[i] + suffix);
            }
        }
    }
}
