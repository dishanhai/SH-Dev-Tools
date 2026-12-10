package com.dishanhai.shdt.tick;
import java.nio.file.Files;

public final class FrameTraceSmoke {
    public static void main(String[] args) throws Exception {
        var target = Files.createTempDirectory("shdt-frames").resolve("frames.csv");
        try {
            var trace = new FrameTrace(3, 0, 100);
            trace.start(10); trace.end(12);
            trace.start(20); trace.end(25);
            trace.gap();
            trace.start(40); trace.end(47);
            trace.start(50); trace.end(55);
            trace.write(target);
            var text = Files.readString(target);
            if (!trace.full() || !text.contains("client,2,FrameStartInterval,10,-1,20,100")
                || !text.contains("client,4,RenderTick,7,-1,40,100")
                || text.contains("client,4,FrameStartInterval") || text.contains("client,5,"))
                throw new AssertionError(text);
        } finally {
            Files.deleteIfExists(target);
            Files.deleteIfExists(target.getParent());
        }
    }
}
