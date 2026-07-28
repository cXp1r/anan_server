# 安安的素描本

![Rust](https://img.shields.io/badge/Rust-stable-red)
![Version](https://img.shields.io/badge/anan--server-1.0.0-green)

## 调试中

<div align="center">
  <img src="docs/image.png" alt="吾辈现在很不舒服，大声对吾辈说话会害吾辈更不舒服，所以——【出去】" width="256" />
  <img src="docs/image1.png" alt="吾辈现在很不舒服，大声对吾辈说话会害吾辈更不舒服，所以——【出去】" width="256" />
</div>

一个用 Rust 写的安安表情图生成工具。项目可以作为 HTTP 服务使用，也可以运行桌面 GUI：输入或复制一段文本后，程序会推断情绪、随机选择对应表情底图，并把文字绘制到安安的素描本上。

## 功能


- 魔女化: 图片资源来源见鸣谢处
- 快速化: 带上表情推断也能极速反应~~(安安酱大头照最速20ms/最慢80ms 非全量加载需要额外60ms+读取文件速度) 本人亲测~~
- 客制化: 支持设置图片为安安大头照或者全身照, 也支持设置文字大小
- 细节化: 字体采用魔裁的字体, 支持自动换行、字体大小设置，以及 `【】` / `[]` 包裹文本的洗脑颜色。
- 情绪推断：使用 `BGE Large ZH v1.5` 计算输入文本与中文情绪原型的语义相似度。
- 两种入口：`anan-server` 提供 HTTP 接口，`anan_gui` 提供全局热键和剪贴板工作流。

## 使用
### 开箱即用
可下载右侧 release 发布的版本，请根据个人需求选择 
| 类别 | 说明 |
| --- | --- |
| anan-gui | 提供聊天软件边写边发功能，单次渲染指定参数功能 |
| anan-server | 提供一个 HTTP 服务器，使用方法见下文，可用于联合 qq 机器人（我就是这么搞的，后续我要迁移到 render-core 搭配插件） |
| render-core | 提供核心的渲染服务 |

### git 部署 
这边建议 `--release` 启动，否则渲染需要 1s 以上

## 项目结构

```text
anan_infer/   # 中文情绪推断
anan_render/  # 图片资源加载与文字渲染
anan_server/  # HTTP 服务
anan_gui/     # 桌面 GUI 与全局热键
docs/         # README 图片
workflows/    # GitHub Release 构建流程
```

## 环境要求

- Rust stable 工具链（含 Cargo）
- Windows、Linux 或 macOS
- 首次加载推断模型时需要网络

## 运行 HTTP 服务

开发模式：

```shell
cargo run -p anan-server
```

发布模式：

```shell
cargo run -p anan-server --release
```

默认监听 `0.0.0.0:8000`。可通过命令行参数指定监听地址和端口：

```shell
cargo run -p anan-server --release -- --host 127.0.0.1 --port 8080
```

图片加载模式通过 `--image-load-mode` 选择：

```shell
cargo run -p anan-server --release -- --image-load-mode realtime
cargo run -p anan-server --release -- --image-load-mode preload
```

`realtime` 为默认模式，每次请求从资源目录读取随机底图；`preload` 会在启动时读取并解码全部分类图片，后续请求从内存中获取随机底图。

首次启动时会自动下载中文语义模型及 ONNX Runtime，并缓存到当前用户的模型缓存目录。下载和预编码完成后服务才会开始监听端口；之后会直接使用缓存，不会重复下载。

## HTTP 接口

```text
GET /?word=<文本>&form=<normal|super>&emotion=<情绪>&isize=<smaller|original>&fsize=<1-255>
```

示例：

```text
http://127.0.0.1:8000/?word=测试&form=normal&isize=smaller&fsize=80
```

| 参数 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `word` | 是 | 无 | 要绘制的文本，不能为空。 |
| `form` | 否 | `normal` | 底图形态，可选 `normal` 或 `super`。 |
| `emotion` | 否 | 自动推断 | 指定表情分类；不传时根据 `word` 自动推断。 |
| `isize` | 否 | `smaller` | `smaller` 返回裁剪图，`original` 返回原始尺寸。 |
| `fsize` | 否 | `80` | FreeType 字体像素高度，取值范围为 `1-255`。 |

可用表情分类取决于 `form`：

```text
normal: angry, cry, cute, disgusted, gloomy, happy, pitiful, scared, shy, surprised
super:  angry, cry, disgusted, happy, speechless
```

成功时响应为 `200 OK`，`Content-Type` 为 `image/png`。缺少 `word`、`form` / `emotion` / `isize` 非法或 `fsize=0` 时返回 `400 Bad Request`。

## 运行 GUI

```shell
cargo run -p anan_gui
```

GUI 默认读取可执行文件同级目录下的 `config.toml`，示例配置见 [anan_gui/config.toml](anan_gui/config.toml)：

```toml
hotkey = "Ctrl+Shift+C"
infer_enabled = true
default_emotion = "happy"
form = "normal"
image_size = "smaller"
font_size = 80
```

GUI 会监听全局热键，复制当前选中文本，渲染成图片写回剪贴板并粘贴。若目标程序以管理员权限运行，Windows 可能会拦截模拟输入；此时需要让 `anan_gui` 与目标程序使用相同权限级别。

## 资源与构建

资源位于 workspace 根目录的 `assets/`，包括两套安安图片和 `SourceHanSerifSC.otf` 字体。`anan_server/build.rs` 与 `anan_gui/build.rs` 会在构建时把资源复制到可执行文件同级的 `assets/` 目录：

```text
target/debug/assets/
target/release/assets/
```

程序通过自身可执行文件的位置查找 `assets/`，因此发布时不能只分发可执行文件，还需要同时带上 `assets/` 目录。

## 发布包

推送任意 Git tag 时，[workflows/ci.yml](workflows/ci.yml) 会在 Windows、Linux 与 macOS Runner 构建 release 包，并自动创建同名 GitHub Release。附件名为：

```text
anan-server-<tag>-<platform>-x86_64.zip
```

发布包包含：

```text
anan-server[.exe]
assets/
```

首次运行发布包时仍需要网络下载语义模型。若运行环境必须离线，需要先在目标用户环境预热模型缓存。

## 检查

```shell
cargo fmt --check
cargo test
```

## 鸣谢

感谢 [b 站 KevinLiu486 的解包脚本和素材](https://www.bilibili.com/opus/1123912238970699814)。
感谢 [gui思路来源](https://github.com/MarkCup-Official/Anan-s-Sketchbook-Chat-Box), 
感谢朋友提供创意。
