package com.dishanhai.shdt.tick;

import com.mojang.logging.LogUtils;
import net.minecraft.client.Minecraft;
import net.minecraftforge.api.distmarker.Dist;
import net.minecraftforge.event.GameShuttingDownEvent;
import net.minecraftforge.event.TickEvent;
import net.minecraftforge.eventbus.api.EventPriority;
import net.minecraftforge.eventbus.api.SubscribeEvent;
import net.minecraftforge.fml.common.Mod;

import java.io.IOException;
import java.nio.file.Path;

@Mod.EventBusSubscriber(modid = "shdt_tick_capture", value = Dist.CLIENT)
public final class ClientFrameCapture {
    private static final int CAPACITY = 120_000;
    private static final String OUTPUT = System.getProperty("shdt.frameCapture", "");
    private static FrameTrace trace;

    private ClientFrameCapture() {}

    @SubscribeEvent(priority = EventPriority.HIGHEST)
    public static void start(TickEvent.RenderTickEvent event) {
        if (OUTPUT.isBlank() || event.phase != TickEvent.Phase.START) return;
        if (Minecraft.getInstance().level == null) {
            if (trace != null) trace.gap();
            return;
        }
        long now = System.nanoTime();
        if (trace == null) trace = new FrameTrace(CAPACITY, now, System.currentTimeMillis());
        trace.start(now);
    }

    @SubscribeEvent(priority = EventPriority.LOWEST)
    public static void end(TickEvent.RenderTickEvent event) {
        if (event.phase == TickEvent.Phase.END && trace != null) trace.end(System.nanoTime());
    }

    @SubscribeEvent
    public static void close(GameShuttingDownEvent event) {
        if (trace == null) return;
        try {
            trace.write(Path.of(OUTPUT));
            LogUtils.getLogger().info("SHDT client frame capture: {} frames (capacity reached: {}) at {}",
                    trace.size(), trace.full(), OUTPUT);
        } catch (IOException | IllegalArgumentException error) {
            LogUtils.getLogger().error("Could not write SHDT client frame capture at {}", OUTPUT, error);
        }
    }
}
