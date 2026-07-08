package com.dishanhai.shanhai_dev.guide;

import guideme.Guide;
import guideme.Guides;
import guideme.internal.MutableGuide;

import net.minecraft.commands.CommandSourceStack;
import net.minecraft.network.chat.Component;
import net.minecraftforge.api.distmarker.Dist;
import net.minecraftforge.fml.DistExecutor;
import net.minecraftforge.fml.loading.FMLEnvironment;

import org.apache.logging.log4j.LogManager;
import org.apache.logging.log4j.Logger;

import java.nio.file.Path;
import java.util.Collection;

/**
 * Guide 热重载工具
 *
 * <h3>两种模式：</h3>
 * <ol>
 *   <li><b>资源包重载</b> ({@code /shdev reload guide}) —
 *       等价于 F3+T，GuideME 的 {@code PreparableReloadListener} 重新 parse 所有 .md 页面。
 *       适合从 jar/资源包读取内容的场景（不需要配置 developmentSourceFolder）。</li>
 *   <li><b>文件系统监听</b> ({@code /shdev guide watch}) —
 *       调用 {@code MutableGuide.watchDevelopmentSources()}，启动文件 Watcher。
 *       每客户端 tick 自动检测变动并重载改动的 .md，无需手动触发。
 *       需要在 {@code GuideBuilder} 中配置 {@code developmentSourceFolder()}。</li>
 * </ol>
 *
 * <p>注：Guide 内容属于 assets（资源包），所有操作仅在客户端/单机环境有意义。</p>
 */
public final class GuideHotReload {

    private static final Logger LOGGER = LogManager.getLogger("shanhai_dev.guide");

    private GuideHotReload() {}

    // ==================== /shdev reload guide ====================

    /**
     * 触发 Minecraft 资源包热重载。
     * GuideME 在 reload listener 里重新 parse 所有 .md 页面。
     */
    public static int reloadGuide(CommandSourceStack src) {
        if (FMLEnvironment.dist.isDedicatedServer()) {
            src.sendFailure(Component.literal(
                    "§c[shdev] guide reload 仅在客户端/单机环境有效（Guide 属于 assets）"));
            return 0;
        }
        src.sendSuccess(() -> Component.literal("§e[shdev] 正在触发资源包重载，Guide 内容随后更新..."), false);
        DistExecutor.unsafeRunWhenOn(Dist.CLIENT, () -> () -> {
            net.minecraft.client.Minecraft mc = net.minecraft.client.Minecraft.getInstance();
            mc.tell(() -> mc.reloadResourcePacks().thenRun(() ->
                    mc.tell(() -> LOGGER.info("[shdev] Guide 资源包重载完成"))));
        });
        return 1;
    }

    // ==================== /shdev guide info ====================

    /**
     * 打印所有已注册 Guide 的 id、startPage 和 developmentSourceFolder 状态。
     */
    public static int printGuideInfo(CommandSourceStack src) {
        Collection<? extends Guide> guides = Guides.getAll();
        if (guides.isEmpty()) {
            src.sendSuccess(() -> Component.literal("§7[shdev] 未找到已注册的 Guide"), false);
            return 1;
        }
        StringBuilder sb = new StringBuilder("§e[shdev] 已注册 Guide（共 " + guides.size() + " 个）：\n");
        for (Guide guide : guides) {
            sb.append("  §d").append(guide.getId()).append("§r");
            sb.append("  start=§7").append(guide.getStartPage()).append("§r");
            if (guide instanceof MutableGuide mg) {
                Path devFolder = mg.getDevelopmentSourceFolder();
                if (devFolder != null) {
                    sb.append("\n    §adevSrc: ").append(devFolder);
                } else {
                    sb.append("\n    §7devSrc: 未配置（热重载需触发资源包 reload）");
                }
            }
            sb.append("\n");
        }
        String message = sb.toString();
        src.sendSuccess(() -> Component.literal(message), false);
        return 1;
    }

    // ==================== /shdev guide watch ====================

    /**
     * 对所有配置了 developmentSourceFolder 的 Guide 启动文件系统 Watcher。
     * <p>
     * Watcher 在后台线程监听文件变动；每客户端 tick 调用 {@code MutableGuide.tick()}
     * 消费变更，自动重新 parse 修改的 .md 文件，无需完整资源包 reload。
     * </p>
     * <p>
     * 若所有 Guide 均未配置 developmentSourceFolder，则此命令无效——
     * 请在 gt_shanhai 的 {@code GuideBuilder} 中添加：
     * {@code .developmentSourceFolder(Paths.get("src/main/resources/assets/gt_shanhai/guides"))}
     * </p>
     */
    public static int startWatch(CommandSourceStack src) {
        if (FMLEnvironment.dist.isDedicatedServer()) {
            src.sendFailure(Component.literal(
                    "§c[shdev] guide watch 仅在客户端/单机环境有效"));
            return 0;
        }
        DistExecutor.unsafeRunWhenOn(Dist.CLIENT, () -> () -> {
            Collection<? extends Guide> guides = Guides.getAll();
            int watched = 0;
            for (Guide guide : guides) {
                if (guide instanceof MutableGuide mg) {
                    Path devFolder = mg.getDevelopmentSourceFolder();
                    if (devFolder != null) {
                        mg.watchDevelopmentSources();
                        watched++;
                        LOGGER.info("[shdev] Guide 文件监听已启动: {} → {}", guide.getId(), devFolder);
                    }
                }
            }
            final int count = watched;
            if (count == 0) {
                LOGGER.warn("[shdev] 所有 Guide 均未配置 developmentSourceFolder，文件监听未启动。"
                        + " 请在 GuideBuilder 中调用 .developmentSourceFolder(path)");
            } else {
                LOGGER.info("[shdev] 共启动 {} 个 Guide 的文件监听", count);
            }
        });
        src.sendSuccess(() -> Component.literal(
                "§a[shdev] guide watch 已触发，详情见客户端日志"), false);
        return 1;
    }
}
