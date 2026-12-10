package com.dishanhai.shdt.tick;

import com.mojang.logging.LogUtils;
import net.minecraftforge.event.TickEvent;
import net.minecraftforge.event.server.ServerStartedEvent;
import net.minecraftforge.event.server.ServerStoppingEvent;
import net.minecraftforge.eventbus.api.EventPriority;
import net.minecraftforge.eventbus.api.SubscribeEvent;
import net.minecraftforge.fml.common.Mod;
import java.nio.file.Path;

@Mod.EventBusSubscriber(modid="shdt_tick_capture")
public final class McpGameEvents {
    private static volatile McpTickWindow window;
    private static long start;
    @SubscribeEvent public static void open(ServerStartedEvent ignored) {
        String dir = System.getenv("SHDT_MCP_DIR");
        if (dir == null || dir.isBlank()) return;
        try { window = new McpTickWindow(Path.of(dir)); }
        catch (Exception e) { LogUtils.getLogger().warn("SHDT MCP telemetry disabled: {}", e.getClass().getSimpleName()); }
    }
    @SubscribeEvent(priority=EventPriority.HIGHEST)
    public static void begin(TickEvent.ServerTickEvent e) {
        if (window != null && e.phase == TickEvent.Phase.START) start = System.nanoTime();
    }
    @SubscribeEvent(priority=EventPriority.LOWEST)
    public static void end(TickEvent.ServerTickEvent e) {
        var w = window;
        if (w != null && e.phase == TickEvent.Phase.END && start != 0) {
            w.add((System.nanoTime()-start)/1000); start=0;
        }
    }
    @SubscribeEvent public static void close(ServerStoppingEvent ignored) {
        var w=window; window=null; start=0; if(w!=null) w.close();
    }
}
