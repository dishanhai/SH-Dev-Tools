package com.dishanhai.shdt.tick;

import com.mojang.brigadier.arguments.IntegerArgumentType;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.logging.LogUtils;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.commands.Commands;
import net.minecraft.network.chat.Component;
import net.minecraftforge.common.MinecraftForge;
import net.minecraftforge.event.RegisterCommandsEvent;
import net.minecraftforge.event.TickEvent;
import net.minecraftforge.event.server.ServerStartedEvent;
import net.minecraftforge.event.server.ServerStoppedEvent;
import net.minecraftforge.event.server.ServerStoppingEvent;
import net.minecraftforge.eventbus.api.EventPriority;
import net.minecraftforge.fml.common.Mod;
import net.minecraftforge.fml.loading.FMLPaths;

import java.nio.file.Path;
import java.time.Instant;
import java.util.UUID;

@Mod("shdt_tick_capture")
public final class TickCaptureMod {
    private static final int DEFAULT_THRESHOLD_MS = 50;
    private static final int DEFAULT_SECONDS = 60;
    private static final org.slf4j.Logger LOGGER = LogUtils.getLogger();
    private CaptureSession session;

    public TickCaptureMod() {
        var bus = MinecraftForge.EVENT_BUS;
        bus.addListener(this::register);
        bus.addListener(this::serverStarted);
        bus.addListener(this::serverStopping);
        bus.addListener(this::serverStopped);
        bus.addListener(EventPriority.HIGHEST, this::tickStart);
        bus.addListener(EventPriority.LOWEST, this::tickEnd);
    }

    private void register(RegisterCommandsEvent event) {
        event.getDispatcher().register(Commands.literal("shdt")
                .requires(source -> source.hasPermission(2))
                .then(Commands.literal("ticks")
                        .then(Commands.literal("start").executes(ctx -> commandStart(ctx, DEFAULT_THRESHOLD_MS, DEFAULT_SECONDS))
                                .then(Commands.argument("threshold_ms", IntegerArgumentType.integer(10, 10_000))
                                        .executes(ctx -> commandStart(ctx, get(ctx, "threshold_ms"), DEFAULT_SECONDS))
                                        .then(Commands.argument("seconds", IntegerArgumentType.integer(1, 3600))
                                                .executes(ctx -> commandStart(ctx, get(ctx, "threshold_ms"), get(ctx, "seconds"))))))
                        .then(Commands.literal("status").executes(ctx -> {
                            if (!running()) {
                                ctx.getSource().sendSuccess(() -> message("inactive", "No active tick capture."), false);
                                return 0;
                            }
                            Path file = session.output();
                            ctx.getSource().sendSuccess(() -> message("active", "Recording server ticks: %s", file), false);
                            return 1;
                        }))
                        .then(Commands.literal("stop").executes(ctx -> {
                            if (!running()) {
                                ctx.getSource().sendFailure(message("inactive", "No active tick capture."));
                                return 0;
                            }
                            Path file = session.output();
                            session.stop("command");
                            ctx.getSource().sendSuccess(() -> message("stopping", "Tick capture finishing: %s", file), false);
                            return 1;
                        }))));
    }

    private void serverStarted(ServerStartedEvent event) {
        String path = System.getenv("SH_TICK_JSONL");
        if (path != null && !path.isBlank() && !running()) {
            start(Path.of(path), DEFAULT_THRESHOLD_MS, 120);
        }
    }

    private void serverStopping(ServerStoppingEvent event) {
        if (running()) session.stop("server_stop");
    }

    private void serverStopped(ServerStoppedEvent event) {
        if (!running()) return;
        session.stop("server_stop");
        try {
            session.join(500);
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
        }
    }

    private void tickStart(TickEvent.ServerTickEvent event) {
        if (event.phase == TickEvent.Phase.START && running()) session.startTick();
    }

    private void tickEnd(TickEvent.ServerTickEvent event) {
        if (event.phase == TickEvent.Phase.END && running()) session.endTick();
    }

    private int commandStart(CommandContext<CommandSourceStack> ctx, int threshold, int seconds) {
        if (running()) {
            ctx.getSource().sendFailure(message("busy", "A tick capture is already active."));
            return 0;
        }
        var path = FMLPaths.GAMEDIR.get().resolve("captures/shdt")
                .resolve("ticks-" + Instant.now().toEpochMilli() + "-" + UUID.randomUUID() + ".jsonl");
        start(path, threshold, seconds);
        ctx.getSource().sendSuccess(
                () -> message("started", "Recording ticks for %s s (stack threshold %s ms): %s", seconds, threshold, path),
                false);
        return 1;
    }

    private void start(Path path, int threshold, int seconds) {
        session = new CaptureSession(path, threshold, seconds,
                error -> LOGGER.error("SHDT tick capture failed for {}", path, error));
        LOGGER.info("SHDT recording server ticks: {}", path);
    }

    private boolean running() { return session != null && !session.done(); }

    private static int get(CommandContext<CommandSourceStack> ctx, String name) {
        return IntegerArgumentType.getInteger(ctx, name);
    }

    private static Component message(String key, String fallback, Object... args) {
        // Clients without the server-only mod still receive a readable fallback.
        return Component.translatableWithFallback("shdt.ticks." + key, fallback, args);
    }
}
