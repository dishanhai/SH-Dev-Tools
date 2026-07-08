package com.dishanhai.shanhai_dev;

import net.minecraftforge.common.ForgeConfigSpec;

/**
 * shanhai_dev 配置
 * 路径：config/shanhai_dev/shanhai_dev-common.toml
 */
public final class ShanhaiDevConfig {

    public static final ForgeConfigSpec COMMON_SPEC;
    public static final ShanhaiDevConfig COMMON;

    static {
        ForgeConfigSpec.Builder builder = new ForgeConfigSpec.Builder();
        COMMON = new ShanhaiDevConfig(builder);
        COMMON_SPEC = builder.build();
    }

    // ===== 全局开关 =====
    /** false → 所有开发者功能禁用，防止意外在公共服上留有后门 */
    public final ForgeConfigSpec.BooleanValue devMode;

    // ===== 功能开关 =====
    /** 是否启用详细的调试日志输出 */
    public final ForgeConfigSpec.BooleanValue verboseLogging;

    private ShanhaiDevConfig(ForgeConfigSpec.Builder b) {
        b.comment("shanhai_dev — 开发者工具箱配置（仅内部使用）").push("general");

        devMode = b.comment(
                "主开关。true = 开发者模式（所有功能生效）；false = 所有 shanhai_dev 功能完全禁用。",
                "正式服部署时建议设为 false 或直接移除本模组。")
                .define("devMode", true);

        verboseLogging = b.comment("是否在日志中输出额外调试信息。")
                .define("verboseLogging", false);

        b.pop();
    }

    /** 快捷判断：开发者模式是否开启 */
    public static boolean isDevMode() {
        return COMMON.devMode.get();
    }
}
