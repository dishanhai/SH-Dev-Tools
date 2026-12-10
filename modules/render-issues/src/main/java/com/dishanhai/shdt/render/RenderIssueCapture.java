package com.dishanhai.shdt.render;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.blaze3d.platform.InputConstants;
import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.logging.LogUtils;
import net.minecraft.SharedConstants;
import net.minecraft.Util;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.Screenshot;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.network.chat.Component;
import net.minecraftforge.api.distmarker.Dist;
import net.minecraftforge.client.event.RegisterKeyMappingsEvent;
import net.minecraftforge.client.settings.KeyConflictContext;
import net.minecraftforge.client.settings.KeyModifier;
import net.minecraftforge.event.TickEvent;
import net.minecraftforge.eventbus.api.SubscribeEvent;
import net.minecraftforge.fml.ModList;
import net.minecraftforge.fml.common.Mod;
import org.lwjgl.glfw.GLFW;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;

@Mod.EventBusSubscriber(modid = RenderIssuesMod.ID, value = Dist.CLIENT)
public final class RenderIssueCapture {
    private static final String GROUP = "key.categories.shdt.render_issues";
    private static final KeyMapping CAPTURE = new KeyMapping("key.shdt.render_issues.capture",
            KeyConflictContext.IN_GAME, KeyModifier.CONTROL, InputConstants.Type.KEYSYM, GLFW.GLFW_KEY_F9, GROUP);
    private static final KeyMapping EDIT = new KeyMapping("key.shdt.render_issues.edit",
            KeyConflictContext.IN_GAME, KeyModifier.CONTROL, InputConstants.Type.KEYSYM, GLFW.GLFW_KEY_F10, GROUP);
    private static final int FRAME_COUNT = 3;
    private static final int FRAME_STEP = 2;
    private static int frame;
    private static Burst active;
    private static boolean saving;
    private static Path lastCapture;

    private record Shot(NativeImage image, JsonObject metadata) {}
    private record Burst(ClientLevel level, int start, Path path, List<Shot> shots) {}

    @Mod.EventBusSubscriber(modid = RenderIssuesMod.ID, value = Dist.CLIENT, bus = Mod.EventBusSubscriber.Bus.MOD)
    public static final class Keys {
        @SubscribeEvent
        public static void register(RegisterKeyMappingsEvent event) {
            event.register(CAPTURE);
            event.register(EDIT);
        }
    }

    @SubscribeEvent
    public static void capture(TickEvent.RenderTickEvent event) {
        if (event.phase != TickEvent.Phase.END) return;
        frame++;
        boolean capture = drain(CAPTURE), edit = drain(EDIT);
        Minecraft client = Minecraft.getInstance();
        if (active != null && (active.level() != client.level || client.screen != null)) {
            close(active);
            active = null;
            message(client, "partial");
        }
        if (active == null && !saving && client.level != null && client.screen == null && capture) {
            Path folder = client.gameDirectory.toPath().resolve("captures/shdt-render-issues")
                    .resolve("issue-" + Instant.now().toEpochMilli() + "-" + UUID.randomUUID());
            active = new Burst(client.level, frame, folder, new ArrayList<>(FRAME_COUNT));
        }
        if (edit && active == null && !saving && client.level != null && client.screen == null) {
            if (lastCapture == null) message(client, "no_last");
            else openEditor(client, lastCapture);
        }
        Burst burst = active;
        if (burst == null || frame - burst.start() != burst.shots().size() * FRAME_STEP) return;
        try {
            JsonObject metadata = metadata(client, burst, frame - burst.start());
            var image = Screenshot.takeScreenshot(client.getMainRenderTarget());
            burst.shots().add(new Shot(image, metadata));
            if (burst.shots().size() == FRAME_COUNT) {
                active = null;
                saving = true;
                Util.ioPool().execute(() -> save(client, burst));
            }
        } catch (RuntimeException failure) {
            close(burst);
            active = null;
            saving = false;
            LogUtils.getLogger().error("Cannot capture SHDT render artifact", failure);
            message(client, "failed");
        }
    }

    private static boolean drain(KeyMapping key) {
        boolean pressed = false;
        while (key.consumeClick()) pressed = true;
        return pressed;
    }

    private static JsonObject metadata(Minecraft client, Burst burst, int offset) {
        var target = client.getMainRenderTarget();
        var camera = client.gameRenderer.getMainCamera();
        var position = camera.getPosition();
        var info = new JsonObject();
        info.addProperty("frame_offset", offset);
        info.addProperty("pixel_width", target.width);
        info.addProperty("pixel_height", target.height);
        info.addProperty("dimension", burst.level().dimension().location().toString());
        info.addProperty("camera_x", position.x);
        info.addProperty("camera_y", position.y);
        info.addProperty("camera_z", position.z);
        info.addProperty("yaw", camera.getYRot());
        info.addProperty("pitch", camera.getXRot());
        info.addProperty("camera_mode", client.options.getCameraType().name());
        info.addProperty("configured_fov", client.options.fov().get());
        info.addProperty("gui_scale", client.getWindow().getGuiScale());
        return info;
    }

    private static void save(Minecraft client, Burst burst) {
        try {
            Files.createDirectories(burst.path().getParent());
            Files.createDirectory(burst.path());
            var manifest = new JsonObject();
            manifest.addProperty("schema", 1);
            manifest.addProperty("issue", IssueMetadata.Kind.UNCLASSIFIED.id());
            manifest.addProperty("classification", "unclassified");
            manifest.addProperty("source", "minecraft_main_render_target");
            manifest.addProperty("minecraft", SharedConstants.getCurrentVersion().getName());
            var mods = new JsonObject();
            for (String id : new String[]{"gt_shanhai", "oculus", "embeddium", "iris", "sodium"}) {
                ModList.get().getModContainerById(id).ifPresent(m -> mods.addProperty(id, m.getModInfo().getVersion().toString()));
            }
            manifest.add("relevant_mods", mods);
            var frames = new JsonArray();
            int index = 0;
            for (Shot shot : burst.shots()) {
                String name = "frame-" + ++index + ".png";
                shot.image().writeToFile(burst.path().resolve(name));
                shot.metadata().addProperty("file", name);
                frames.add(shot.metadata());
            }
            manifest.add("frames", frames);
            IssueMetadata.write(burst.path().resolve(IssueMetadata.FILE), manifest);
            client.execute(() -> {
                lastCapture = burst.path();
                message(client, "saved", burst.path().toString());
                if (client.screen == null && client.level == burst.level()) {
                    client.setScreen(new IssueLabelScreen(lastCapture,
                            new IssueMetadata.Label(IssueMetadata.Kind.UNCLASSIFIED, "", "")));
                }
            });
        } catch (IOException | RuntimeException failure) {
            LogUtils.getLogger().error("Cannot save SHDT render artifact to {}", burst.path(), failure);
            client.execute(() -> message(client, "failed"));
        } finally {
            close(burst);
            client.execute(() -> saving = false);
        }
    }

    private static void openEditor(Minecraft client, Path path) {
        saving = true;
        Util.ioPool().execute(() -> {
            try {
                IssueMetadata.Label label = IssueMetadata.readLabel(path);
                client.execute(() -> {
                    if (client.screen == null && client.level != null) client.setScreen(new IssueLabelScreen(path, label));
                });
            } catch (IOException | RuntimeException failure) {
                LogUtils.getLogger().error("Cannot read SHDT issue {}", path, failure);
                client.execute(() -> message(client, "edit_failed"));
            } finally {
                client.execute(() -> saving = false);
            }
        });
    }

    private static void close(Burst burst) {
        for (Shot shot : burst.shots()) shot.image().close();
    }

    private static void message(Minecraft client, String key, Object... args) {
        client.gui.getChat().addMessage(Component.translatable("shdt.render_issues." + key, args));
    }
}
