package com.dishanhai.shanhai_dev;

import net.minecraftforge.common.MinecraftForge;
import net.minecraftforge.event.RegisterCommandsEvent;
import net.minecraftforge.fml.ModLoadingContext;
import net.minecraftforge.fml.common.Mod;
import net.minecraftforge.fml.config.ModConfig;
import net.minecraftforge.fml.javafmlmod.FMLJavaModLoadingContext;

import com.dishanhai.shanhai_dev.command.DevCommands;

import org.apache.logging.log4j.LogManager;
import org.apache.logging.log4j.Logger;

/**
 * shanhai_dev — gt_shanhai 开发者专用附属
 *
 * 加载顺序：gt_shanhai AFTER → shanhai_dev
 * 仅供开发者本地使用，不随 gt_shanhai 公开分发。
 */
@Mod(ShanhaiDevMod.MOD_ID)
public class ShanhaiDevMod {

    public static final String MOD_ID = "shanhai_dev";
    public static final Logger LOGGER = LogManager.getLogger(MOD_ID);

    public ShanhaiDevMod() {
        LOGGER.info("=== ShanhaiDevMod 构造开始 ===");

        // 注册配置
        ModLoadingContext.get().registerConfig(
                ModConfig.Type.COMMON,
                ShanhaiDevConfig.COMMON_SPEC,
                "shanhai_dev/shanhai_dev-common.toml");

        // 注册命令
        MinecraftForge.EVENT_BUS.addListener(
                (RegisterCommandsEvent event) -> DevCommands.register(event));

        LOGGER.info("ShanhaiDevMod 初始化完成 — devMode={}",
                ShanhaiDevConfig.isDevMode());
    }
}
