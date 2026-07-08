# shanhai_dev - 山海开发工具箱

[![License: LGPL v3](https://img.shields.io/badge/License-LGPL_v3-blue.svg)](https://www.gnu.org/licenses/lgpl-3.0)
[![Minecraft](https://img.shields.io/badge/Minecraft-1.20.1-green.svg)](https://www.minecraft.net/)
[![Forge](https://img.shields.io/badge/Forge-47.4.16-orange.svg)](https://files.minecraftforge.net/)

> **gt_shanhai 模组开发专用附属** — 提供热重载、开发者命令等开发辅助功能

## 📋 项目简介

shanhai_dev 是 [gt_shanhai](../gt_shanhai) 模组的配套开发工具，提供开发阶段必需的热重载、调试命令和资源管理功能。

**核心特性：**
- 🔄 **GuideME 热重载** - 支持资源包重载和文件系统实时监听
- ⌨️ **开发者命令** - 完整的 `/shdev` 命令系统
- 🛠️ **开发配置** - 灵活的开发模式开关和日志控制
- 📦 **依赖共享** - 复用 gt_shanhai 的所有运行时依赖

**注意：** 本模组仅供开发者本地使用，不随 gt_shanhai 公开分发。

---

## ⚙️ 环境要求

| 组件 | 版本 |
|------|------|
| Minecraft | 1.20.1 |
| Forge | 47.4.16 |
| Java | 17 |
| Gradle | 8.8 |
| **依赖模组** | |
| gt_shanhai | 最新版本 |
| GTCEu | 1.4.4+ |
| GTLCore | 1.2.2.8-fix6+ |
| KubeJS | 2001.6.5-build.14+ |
| GuideME | （GTCEu 内置） |

---

## 🚀 构建与部署

### 1. 前置准备

确保 gt_shanhai 项目已成功构建，shanhai_dev 会引用以下路径：

```
../gt_shanhai/libs/           # 共享依赖 jar
../gt_shanhai/build/libs/gt_shanhai.jar  # gt_shanhai 主模组
```

### 2. 构建命令

```bash
# Windows PowerShell
cd C:\Users\dishanhai\Desktop\shanhai_dev
.\gradlew build --no-daemon

# 构建产物位于
.\build\libs\shanhai_dev-1.0.jar
```

### 3. 部署到游戏端

```bash
# 复制到对应游戏实例的 mods 目录
copy build\libs\shanhai_dev-1.0.jar D:\minecraft\gtl\.minecraft\versions\八周目\.minecraft\versions\GTL八周目2号\.minecraft\versions\GTL八周目2\mods\
```

**加载顺序：** gt_shanhai → shanhai_dev（通过 `mods.toml` 强制依赖）

---

## 📖 使用指南

### 开发模式配置

首次运行后会生成配置文件：`config/shanhai_dev/shanhai_dev-common.toml`

```toml
[general]
    # 开发模式总开关（关闭后 /shdev 命令不可用）
    devMode = true
    
    # 详细日志输出
    verboseLogging = false
```

### 命令系统

所有命令需要 OP 权限（等级 2）且开启 `devMode`。

#### 基础命令

```
/shdev info
```
显示模组版本、开发模式状态和日志配置。

---

#### GuideME 热重载

<thinking>
GuideME 是 GTCEu 内置的文档系统，shanhai_dev 提供了两种热重载方式。我需要清楚地说明两种方式的区别和使用场景。
</thinking>

**方式一：资源包重载（推荐用于首次测试）**

```
/shdev reload guide
```

- 等价于 `F3+T`，完整重载所有资源包
- GuideME 的 `PreparableReloadListener` 重新解析所有 `.md` 页面
- 适用于从 jar/资源包读取内容的场景

**方式二：文件系统监听（推荐用于持续开发）**

```
/shdev guide watch
```

- 启动后台文件 Watcher，每客户端 tick 自动检测 `.md` 文件变动
- 仅重载修改的文件，无需完整资源包重载
- 需要在 gt_shanhai 的 `GuideBuilder` 中配置：
  ```java
  .developmentSourceFolder(Paths.get("src/main/resources/assets/gt_shanhai/guides"))
  ```

**查看 Guide 状态**

```
/shdev guide info
```

显示所有已注册 Guide 的 ID、起始页和开发源文件夹配置状态。

---

#### 数据导出与测试

```
/shdev dump help     # 数据导出命令帮助（预留扩展）
/shdev test help     # 测试命令帮助（预留扩展）
```

---

## 🏗️ 项目结构

```
shanhai_dev/
├── src/main/java/com/dishanhai/shanhai_dev/
│   ├── ShanhaiDevMod.java          # 模组主类
│   ├── ShanhaiDevConfig.java       # 配置管理
│   ├── command/
│   │   └── DevCommands.java        # /shdev 命令树
│   └── guide/
│       └── GuideHotReload.java     # GuideME 热重载实现
├── src/main/resources/
│   └── META-INF/
│       └── mods.toml                # 模组元数据
├── build.gradle                     # Gradle 构建脚本
├── gradle.properties                # 模组版本和依赖配置
└── README.md                        # 本文档
```

---

## 🔧 开发说明

### 添加新命令

在 `DevCommands.java` 的 `buildRoot()` 中添加新的命令分支：

```java
private static LiteralArgumentBuilder<CommandSourceStack> buildRoot() {
    return Commands.literal("shdev")
            // ... 现有命令 ...
            .then(buildYourNewCommand());
}

private static LiteralArgumentBuilder<CommandSourceStack> buildYourNewCommand() {
    return Commands.literal("yourcommand")
            .executes(ctx -> {
                // 命令逻辑
                return 1;
            });
}
```

### 扩展热重载目标

参考 `GuideHotReload.java` 的模式，为其他资源类型（如模型、纹理）实现类似的热重载机制。

### 依赖管理

本项目复用 gt_shanhai 的依赖配置，避免重复管理。如需添加新依赖：

1. 优先在 gt_shanhai 的 `libs/` 添加
2. 若为 shanhai_dev 专用依赖，在 `build.gradle` 中单独声明

---

## 📜 许可协议

本项目采用 [GNU Lesser General Public License v3.0 (LGPL-3.0)](https://www.gnu.org/licenses/lgpl-3.0.html) 开源协议。

### 核心条款

- ✅ **商业使用** - 允许商业使用
- ✅ **修改** - 允许修改源代码
- ✅ **分发** - 允许分发原版或修改版
- ✅ **专利授权** - 提供专利授权
- ✅ **私人使用** - 允许私人使用
- ⚠️ **引用声明** - 修改后需声明变更
- ⚠️ **相同许可** - 衍生作品需使用相同或兼容协议
- ⚠️ **源码公开** - 分发时需提供源代码访问方式

### 免责声明

本软件按"原样"提供，不提供任何明示或暗示的保证。在任何情况下，作者或版权持有人均不对因使用本软件而产生的任何索赔、损害或其他责任负责。

---

## 👤 作者

**山海恒长在 (dishanhai)**

- 允许使用、修改、分发和再分发代码
- 遵循 LGPL-3.0 协议条款

---

## 🔗 相关项目

- [gt_shanhai](../gt_shanhai) - 山海的神人私货（GTCEu 附属模组）
- [GTCEu](https://github.com/GregTechCEu/GregTech-Modern) - GregTech Community Edition Unofficial
- [GTLCore](https://github.com/wchen1990/GTLCore) - GTL 核心模组

---

## 📝 更新日志

### v1.0 (2026-07-08)

**初始版本**
- ✨ 实现 `/shdev` 命令系统
- ✨ GuideME 双模式热重载（资源包 + 文件监听）
- ✨ 开发模式配置管理
- 📚 完整文档和使用指南

---

## 🤝 贡献指南

本项目为内部开发工具，不接受外部贡献。如有问题或建议，请直接联系项目作者。

---

## ⚠️ 注意事项

1. **仅限开发环境使用** - 本模组包含调试功能，不应在生产环境部署
2. **性能影响** - 文件监听会占用额外资源，发布版本请移除本模组
3. **客户端依赖** - 所有功能仅在客户端/单机环境有效（专用服务器无法使用）
4. **依赖顺序** - 必须在 gt_shanhai 之后加载，加载顺序由 `mods.toml` 强制保证

---

<div align="center">

**开发者工具 | 仅供内部使用 | 遵循 LGPL-3.0**

Made with ❤️ by 山海恒长在

</div>
