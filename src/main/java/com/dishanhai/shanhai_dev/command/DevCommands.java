package com.dishanhai.shanhai_dev.command;

import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.context.CommandContext;
import com.dishanhai.shanhai_dev.ShanhaiDevConfig;
import com.dishanhai.shanhai_dev.guide.GuideHotReload;

import net.minecraft.commands.CommandSourceStack;
import net.minecraft.commands.Commands;
import net.minecraft.network.chat.Component;
import net.minecraftforge.event.RegisterCommandsEvent;

/**
 * /shdev — 开发者命令入口
 *
 * 命令结构：
 *   /shdev info                   — 版本和状态
 *   /shdev reload                 — 显示可重载目标列表
 *   /shdev reload guide           — 热重载 GuideME 内容（触发资源包 reload）
 *   /shdev guide info             — 显示已注册的 Guide 列表和状态
 *   /shdev guide watch            — 启用文件系统实时监听（需配置 developmentSourceFolder）
 *   /shdev dump help              — 数据导出系列
 *   /shdev test help              — 测试系列
 */
public final class DevCommands {

    private DevCommands() {}

    public static void register(RegisterCommandsEvent event) {
        CommandDispatcher<CommandSourceStack> dispatcher = event.getDispatcher();
        dispatcher.register(buildRoot());
    }

    // ===== 根节点 =====

    private static LiteralArgumentBuilder<CommandSourceStack> buildRoot() {
        return Commands.literal("shdev")
                .requires(src -> src.hasPermission(2) && ShanhaiDevConfig.isDevMode())
                .then(Commands.literal("info").executes(DevCommands::execInfo))
                .then(buildReload())
                .then(buildGuide())
                .then(buildDump())
                .then(buildTest());
    }

    // ===== /shdev info =====

    private static int execInfo(CommandContext<CommandSourceStack> ctx) {
        String version = net.minecraftforge.fml.ModList.get()
                .getModContainerById("shanhai_dev")
                .map(c -> c.getModInfo().getVersion().toString())
                .orElse("unknown");
        ctx.getSource().sendSuccess(() -> Component.literal(
                "§d[shanhai_dev v" + version + "]§r"
                + "  devMode=§a" + ShanhaiDevConfig.isDevMode()
                + "§r  verboseLogging=§a" + ShanhaiDevConfig.COMMON.verboseLogging.get()),
                false);
        return 1;
    }

    // ===== /shdev reload =====

    private static LiteralArgumentBuilder<CommandSourceStack> buildReload() {
        return Commands.literal("reload")
                // /shdev reload — 列出可重载目标
                .executes(ctx -> {
                    ctx.getSource().sendSuccess(() -> Component.literal(
                            "§e[shdev reload]§r 可用子命令:\n"
                            + "  guide — 热重载 GuideME 页面（触发资源包 reload）"),
                            false);
                    return 1;
                })
                // /shdev reload guide
                .then(Commands.literal("guide").executes(DevCommands::execReloadGuide));
    }

    /**
     * 触发 Minecraft 资源包热重载。
     * GuideME 在 PrepareableReloadListener 里重新 parse 所有 .md 页面，
     * 因此这是完整的 Guide 热重载（等价于 F3+T）。
     * <p>
     * 此调用最终落到客户端；专用服务器上会收到警告提示。
     */
    private static int execReloadGuide(CommandContext<CommandSourceStack> ctx) {
        return GuideHotReload.reloadGuide(ctx.getSource());
    }

    // ===== /shdev guide =====

    private static LiteralArgumentBuilder<CommandSourceStack> buildGuide() {
        return Commands.literal("guide")
                // /shdev guide info
                .then(Commands.literal("info").executes(DevCommands::execGuideInfo))
                // /shdev guide watch
                .then(Commands.literal("watch").executes(DevCommands::execGuideWatch));
    }

    /** 列出所有已注册 Guide，显示 id / startPage / developmentSourceFolder 状态 */
    private static int execGuideInfo(CommandContext<CommandSourceStack> ctx) {
        return GuideHotReload.printGuideInfo(ctx.getSource());
    }

    /**
     * 对所有配置了 developmentSourceFolder 的 Guide 启动文件系统 Watcher。
     * Watcher 每客户端 tick 检查修改，自动重新 parse 改动的 .md 文件，
     * 不需要触发完整资源包 reload。
     */
    private static int execGuideWatch(CommandContext<CommandSourceStack> ctx) {
        return GuideHotReload.startWatch(ctx.getSource());
    }

    // ===== /shdev dump =====

    private static LiteralArgumentBuilder<CommandSourceStack> buildDump() {
        return Commands.literal("dump")
                .then(Commands.literal("help").executes(ctx -> {
                    ctx.getSource().sendSuccess(() -> Component.literal(
                            "§e[shdev dump]§r 可用子命令:\n"
                            + "  help — 显示本帮助"),
                            false);
                    return 1;
                }));
    }

    // ===== /shdev test =====

    private static LiteralArgumentBuilder<CommandSourceStack> buildTest() {
        return Commands.literal("test")
                .then(Commands.literal("help").executes(ctx -> {
                    ctx.getSource().sendSuccess(() -> Component.literal(
                            "§e[shdev test]§r 可用子命令:\n"
                            + "  help — 显示本帮助"),
                            false);
                    return 1;
                }));
    }
}
