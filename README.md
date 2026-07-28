# 安安的素描本

![Rust](https://img.shields.io/badge/Rust-1.85+-red)
![Version](https://img.shields.io/badge/version-1.0.0-green)

## 调试中

<div align="center">
  <img src="docs/image.png" alt="吾辈现在很不舒服，大声对吾辈说话会害吾辈更不舒服，所以——【出去】" width="256" />
  <img src="docs/image1.png" alt="吾辈现在很不舒服，大声对吾辈说话会害吾辈更不舒服，所以——【出去】" width="256" />
</div>

一个 Rust HTTP 轻量级服务器：根据请求在安安的素描本上写字, 会自动换行.


## 功能介绍
- 魔女化: 图片资源来源见鸣谢处
- 快速化: 带上表情推断也能极速反应~~(安安酱大头照最速20ms/最慢80ms 非全量加载需要额外60ms+读取文件速度) 本人亲测~~
- 表情推断: 目前调校的不是很好, 但是还是能用, 后续跟进ollama和在线api支持以及图片描述详细化
- 客制化: 支持设置图片为安安大头照或者全身照, 也支持设置文字大小
- 细节化: 字体采用魔裁的字体, 当检测到使用【】/[] 时会将符号和其内容设置成洗脑魔法颜色


服务会对 `word` 做中文情绪推断，并只从对应类别随机选择原图：`angry`、`cry`、`cute`、`disgusted`、`gloomy`、`happy`、`pitiful`、`shy`、`surprised`。
类别由 `BGE Small ZH v1.5` 与九条中文情绪原型的语义相似度确定。

请求参数介绍
| 参数 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `word` | 是 | 无 | 要绘制的文本，不能为空。 |
| `isize` | 否 | `smaller` | `smaller` 返回居中裁剪的 `1300x1300` 图片。~~安安酱大头照~~；`original` 返回原始尺寸。~~安安酱全身照~~ |
| `fsize` | 否 | `80` | FreeType 字体像素高度，取值范围为 `1-255`。 |

## 环境

- Rust stable 工具链（含 Cargo）
- Windows、Linux 或 macOS

## 本地运行

开发模式：

```shell
cargo run
```

发布模式：

```shell
cargo run --release
```

默认监听 `0.0.0.0:8000`。可通过命令行参数指定监听地址和端口：

```shell
cargo run --release -- --host 127.0.0.1 --port 8080
```

图片加载模式通过 `--image-load-mode` 选择：

```shell
cargo run --release -- --image-load-mode realtime
cargo run --release -- --image-load-mode preload
```

`realtime` 为默认模式，每次请求从资源目录读取随机底图；`preload` 会在启动时读取并解码全部分类图片，后续请求从内存中获取随机底图。

首次启动时会自动下载中文语义模型及 ONNX Runtime，并缓存到当前用户的模型缓存目录；此阶段需要网络，服务会在下载和预编码九个类别完成后才开始监听端口。之后会直接使用缓存，不会再次下载。模型缓存不在 `assets/` 内。

## 接口

```text
GET /?word=<文本>&isize=<smaller|original>&fsize=<1-255>
```

示例：

```text
http://127.0.0.1:8000/?word=测试&isize=smaller&fsize=80
```


成功时响应为 `200 OK`，`Content-Type` 为 `image/png`。缺少 `word`、`isize` 非法或 `fsize=0` 时返回 `400 Bad Request`。

## 资源与构建

项目资源统一存放于 `src/assets/`，包括不同表情的安安、魔裁原装字体。`build.rs` 会在每次 `cargo build`、`cargo run` 或测试构建时将该目录复制到可执行文件同级目录：

```text
src/assets/ # 源资源目录
```

程序始终通过自身可执行文件的位置查找 `assets/`，因此可以从任意工作目录启动，不依赖项目根目录。

## 发布包

推送任意 Git tag 时，[`.github/workflows/ci.yml`](.github/workflows/ci.yml) 会在 Windows、Linux 与 macOS Runner 构建 release 包，并自动创建同名 GitHub Release。附件名为 `anan-server-<tag>-<platform>-x86_64.zip`，其中包含：

```text
anan-server[.exe]
assets/
```

程序默认监听 `0.0.0.0:8000`。不能只分发可执行文件，否则服务启动时无法加载原图与字体。

首次运行程序时仍需要网络下载语义模型；若运行环境必须离线，需要在目标用户环境预热模型缓存，或在后续版本中将模型目录作为发布资源一并分发。

## 测试

```shell
cargo fmt --check
cargo test
```
## 鸣谢

感谢 [b站大佬KevinLiu486的解包脚本和素材](https://www.bilibili.com/opus/1123912238970699814)
感谢 我朋友的创意
