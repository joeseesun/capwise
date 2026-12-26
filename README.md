[![灵录 Capwise · 录屏结束，剪辑自动搞定。Windows、macOS 和 Linux 的免费开源录屏与剪辑工作台](website/public/assets/social-card.png)](https://capwise.qiaomu.ai/)

# 灵录 Capwise

**中文** · [English](#english) · [官网](https://capwise.qiaomu.ai/) · [24 秒演示](https://capwise.qiaomu.ai/downloads/capwise-demo.mp4?v=voice-1213) · [配乐库](https://capwise.qiaomu.ai/music/) · [报告问题](https://github.com/joeseesun/capwise/issues) · [构建文档](apps/desktop-gpui/README.md) · [许可证](LICENSE)

录教程时，灵录跟着鼠标点击放大操作区域。配置好模型与录后预设，停止录制就能自动听写、校对、隐藏字幕里的口水词并翻译成双语字幕。按文字剪掉说错的片段，再用 CLI 批量导出整套课程。基础录制、编辑与导出免费，无需注册。

## 下载

| 系统                        | 版本                                                                                          | 安装包                                                                                                                       |
| --------------------------- | --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Windows x64                 | [0.3.27 预览版](https://github.com/joeseesun/capwise/releases/tag/v0.3.27-platform-preview.1) | [下载 .exe](https://github.com/joeseesun/capwise/releases/download/v0.3.27-platform-preview.1/Capwise-Windows-x64-Setup.exe) |
| macOS 13.3+ · Apple Silicon | [最新正式版](https://github.com/joeseesun/capwise/releases/latest)                            | [下载 .dmg](https://github.com/joeseesun/capwise/releases/latest/download/Capwise.dmg)                                       |
| Linux x64 · Debian / Ubuntu | [0.3.27 预览版](https://github.com/joeseesun/capwise/releases/tag/v0.3.27-platform-preview.1) | [下载 .deb](https://github.com/joeseesun/capwise/releases/download/v0.3.27-platform-preview.1/Capwise-linux-x86_64.deb)      |
| macOS · Intel               | [0.3.26 预览版](https://github.com/joeseesun/capwise/releases/tag/v0.3.26-platform-preview.1) | [下载 .dmg](https://github.com/joeseesun/capwise/releases/download/v0.3.26-platform-preview.1/Capwise-macOS-Intel.dmg)       |

预览版的功能和稳定性因平台而异。Windows 安装程序可能未签名。请核对对应发布页的附件名称与 SHA-256，保留系统安全检查。更多版本见 [Releases](https://github.com/joeseesun/capwise/releases)。

![灵录编辑器，展示演示工程、双语字幕、配乐与多轨时间线](website/public/assets/multitrack.webp)

本文截图取自 macOS 版灵录，其他系统的界面和可用功能有差异。[下载可编辑工程](https://capwise.qiaomu.ai/downloads/capwise-demo.zip?v=voice-1213)，可以直接试剪。

## 录完之后，少折腾几步

- **操作太细，看不清？** 自动缩放、光标效果与标注，把注意力带到重点。
- **说了太多「嗯、呃、啊」？** 保留原声，只隐藏字幕里的口水词。也能检查建议，一次剪掉对应的声音和画面。
- **画面做好了，还得换工具？** 文字、贴纸、配乐、配音和片头封面继续在同一工程里加工。
- **想一次导出多节课？** 用 [CLI](#命令行批量导出) 校验工程、提取双语 SRT、批量渲染 MP4。

## 你可以用它做什么

| 能力                   | 你得到的结果                                                               |
| ---------------------- | -------------------------------------------------------------------------- |
| 屏幕、摄像头与声音录制 | 录下整屏、窗口或区域，悬浮录制条可自由拖拽并记住位置，截图可标注、复制和保存 |
| 虚拟形象               | 让 2.5D 形象跟随头部动作、表情和声音，支持导入立绘与头像包                 |
| 录后工作流             | 按预设识别字幕、校对和翻译，增强人声、调整美颜与速度。AI 步骤需配置模型    |
| 按文字剪辑             | 选中说错的句子，预览后剪掉对应的画面和声音，也能查找停顿与口头禅           |
| 时间线编辑             | 按标记拆分镜头，用自动缩放、3D 透视、按键显示和箭头突出操作                |
| 字幕工作台             | 在「内容 / 翻译 / 样式」中瞬时编辑字幕、审阅译文、调整外观，AI 校对保护专有名词 |
| 双语字幕               | 选择常见语言或自定义目标语言，原文与译文分别设置颜色、描边、阴影与字体     |
| 音乐与配音             | 边看画面边配音，停录自动落轨。搜索和试听在线配乐，调整音量、闪避与淡入淡出 |
| AI 剪辑助手            | 用一句话提出需求，支持智能粗剪预览与剪前/剪后试听，确认后应用并可撤销      |
| 助手内制作封面         | 从描述到背景生成、标题和时长设置、预览应用，在同一工作区完成               |
| 模型与 ACP 接入        | 配置自己的模型服务，或连接本机已安装并登录的 ACP 助手                      |
| 共享素材库与在线搜索   | 图片、音乐、视频以缩略图管理，跨项目复用；图片与视频搜索分别进入对应来源   |
| 文字与贴纸             | 直接编辑文字、设置动效，使用可搜索的 Emoji 和 Lucide 图标                  |
| 提词器                 | 写稿与读稿分开，支持滚动、调速、跳行和录制联动                             |
| 画面与隐私             | 调整画中画、光标和背景，用关键帧控制图层动画，遮挡敏感信息                 |
| 多平台封面             | 极简三栏封面工坊：摄影棚质感背景、在线搜图与 AI 生图、自动对比度、一键平台安全区开关 |
| 本地项目与导出         | 保存可继续编辑的项目，再导出 MP4、GIF 或 SRT / VTT 字幕                    |

## 开始录制

1. 从[下载表](#下载)选择对应系统和处理器。Windows 运行安装程序，Debian / Ubuntu 用系统安装程序打开 .deb，Mac 打开 DMG 后将 Capwise 拖入「应用程序」。
2. 按需授权屏幕录制、麦克风和摄像头。选择整屏、窗口或区域，也可以导入已有视频。
3. 录完先检查字幕和自动缩放。需要补讲时，边播放边录制配音。调整画幅后导出视频，或单独导出 SRT / VTT。

Apple Silicon Mac 也可以通过 Homebrew 安装正式版：

```bash
brew install --cask joeseesun/tap/capwise
```

AI 功能可选。在「设置 → AI 模型」中分别配置语音识别、内容生成和封面生成。想自己控制录后处理，可以在「通用 → 录后工作流预设」调整或关闭各步骤。

### 用虚拟形象讲解

在摄像头工具栏选择虚拟形象，脸部追踪在本机运行。打开「设置 → 虚拟形象」切换内置角色、导入立绘或头像包，也可以通过内置 CLI 的 `cap-cli avatar` 命令组查看规格、导入和切换形象。具体支持情况取决于平台和版本。

## 跟着真实录屏试剪

[下载「教程试剪」演示工程](https://capwise.qiaomu.ai/downloads/capwise-demo.zip?v=voice-1213) · [看 24 秒导出视频](https://capwise.qiaomu.ai/downloads/capwise-demo.mp4?v=voice-1213)

解压后在灵录里打开 `Studio.cap`。录屏演示如何调节动态壁纸。豆包「云舟」男声和背景音乐分轨保存。7 条双语字幕使用合成语音的字级时间，译文由人工编写。试剪无需调用模型。

1. [看自动缩放](https://capwise.qiaomu.ai/?view=zoom#tour)。灵录根据演示操作轨迹生成 4 段缩放。选中片段就能调整时间和倍率。
2. [对比清理前后](https://capwise.qiaomu.ai/?view=clean#tour)。打开「按文字剪辑视频」，检查 3 处口水词建议。全部应用后，时间线从 24 秒缩短到 21.17 秒。[播放剪后成片](https://capwise.qiaomu.ai/downloads/clean.mp4?v=voice-1213)。
3. [看双语字幕](https://capwise.qiaomu.ai/?view=captions#tour)。调整原文和译文的样式，或[下载双语 SRT](https://capwise.qiaomu.ai/downloads/lesson.srt)。

## 命令行批量导出

下面的命令使用 macOS 安装版内置的 CLI。在示例解压目录运行，先确认输出文件名可用。带 `--json` 的检查结果可交给脚本或 Agent 读取。

```bash
cli=/Applications/Capwise.app/Contents/MacOS/cap-cli
"$cli" --json project validate Studio.cap
"$cli" project captions export Studio.cap --display-mode bilingual --output lesson.srt
"$cli" export Studio.cap -o lesson.mp4 --fps 30 --resolution 1920x1080 --quality web
```

将另一份工程命名为 `Second.cap`，放在同一目录。传入多个工程时，`-o` 指向输出目录。

```bash
mkdir videos
"$cli" export Studio.cap Second.cap -o videos --fps 30 --resolution 1920x1080 --quality web --force-ffmpeg-decoder
```

## 看看实际工作区

### 字幕与文字剪辑

![字幕内容与双语预览](website/public/assets/bilingual.webp)

「内容 / 翻译 / 样式」分开操作，右侧列表打字与画布直改同样即时跟手。原文与译文字体、颜色、描边和阴影独立设置；AI 校对自动保护专有名词与产品名；翻译可选择常见语言，也支持自定义。审阅后导出视频或单独导出 SRT / VTT。

![剪辑后，「嗯、呃、啊」被划掉，时间线同步缩短](website/public/assets/cut.webp)

[听原句并对比剪辑效果](https://capwise.qiaomu.ai/#editing) · ~~嗯，~~先试试暖色调。~~呃，~~再换成冰蓝色。~~啊，~~向右拖动，加快流速。

普通字幕删除只修改文字；明确进入「按文字剪辑视频」，才会剪掉对应的音视频。两种操作的结果不同，应用前请检查范围。

### AI 助手

![灵录 AI 助手与快捷任务](website/public/assets/helper.webp)

在声音标签右侧打开助手，选择模型、发送快捷任务或输入自己的要求。字幕编辑与智能粗剪方案支持逐项保留 / 跳过和剪前 / 剪后试听对比，确认后应用并可撤销。**制作封面会直接调用所配置的图片服务并应用结果**，对话内可预览、继续编辑、换一张或撤销；生成可能收费。

### 画面、素材与提词器

![画面面板中的颜色、边距与圆角](website/public/assets/framing.webp)

素材集中管理，常用内容跨项目复用。文字支持标题、字幕条、标签、高亮等样式，以及独立入场、持续和退场动效。提词器支持写稿和读稿，录制时不用来回找稿子。

![灵录提词器，语音跟读时高亮当前句](website/public/assets/teleprompter.webp)

开启语音跟读，调整阅读线与字号。提词器窗口不会出现在灵录的录屏中。

### 多平台封面

![封面工作台里的平台安全区、手机缩略图与版式模板](website/public/assets/covers.webp)

全新极简三栏封面工作台（「模板 / 背景 / 图层」），内置 12 款干净的摄影棚质感背景和 8 套 60-30-10 配色方案，并支持 Unsplash / Pixabay 在线搜图、内置壁纸、视频取帧和本地 / AI 生图。切换任何背景都会自动判断明暗并适配浅色 / 深色文字，支持直选文字颜色、一键黑白反转和自动扩框调字号。标签栏下方与画布顶栏常驻「平台安全区」一键开关，快速切换 YouTube、B 站、小红书和视频号安全区，导出独立 PNG 或保留为可编辑片头。

## AI 助手如何工作

```text
描述目标 → 生成方案 → 查看修改前后 → 应用 → 继续调整 / 撤销
```

可以这样说：

- 「润色这些字幕，保留人名、数字和原意。」
- 「隐藏字幕中的口头禅。」
- 「把字幕翻译成法语，并显示双语。」
- 「把第一条背景音乐调低 6 dB。」
- 「做一个深红色的产品演示封面，时长 1 秒。」

助手会先展示方案。对话中的模型选择只影响当前助手会话；你可以搜索模型，也可以进入模型设置管理服务。输入框支持 **⌘ Enter 发送**，运行中可以停止。

封面背景通过你配置的图片服务生成并应用，可以继续编辑、换图或撤销。新封面默认 1 秒，时长可编辑；标题仍然是可修改的文字。请先确认服务配置和费用。

### 配置你的模型

| 设置页                         | 用途                                                                                 |
| ------------------------------ | ------------------------------------------------------------------------------------ |
| 字幕识别                       | 把音频识别为字幕                                                                     |
| 内容生成                       | 字幕校对、翻译和编辑助手                                                             |
| 封面生成                       | 生成封面背景，支持自定义地址和模型 ID，配置方法见 [封面生图](docs/image-generation.md) |
| 内容生成 → 本地 AI 助手（ACP） | 检测并连接已安装的助手，读取可用模型                                                 |

需要 API Key 的服务先填写密钥，再获取并选择模型；提供商没有开放模型列表时，可以手动填写模型 ID。火山方舟也支持以 `ep-…` 开头的推理接入点。

快捷按钮会直接发送任务，显示简短名称，背后使用完整的任务提示词。助手会把允许隐藏的口头禅范围一并交给模型；无效方案会自动修正一次，仍失败时保留原项目。

输入框旁的「技能」可搜索本机常见技能目录中的 `SKILL.md`，或导入指定文件。只发送当前选中的技能正文给所选 API / ACP 模型；技能脚本和引用文件不会自动执行或读取。修改仍通过灵录的预览、应用和撤销流程。

ACP 使用本机已有的登录状态。不同适配器的安装、登录和模型支持不同；检测到命令不代表已经登录成功。灵录中的 ACP 编辑助手仅提出可审阅的修改方案，不授予它终端或文件读写权限。

## 数据与费用

- 项目和媒体保存在本机，基础编辑无需云端账号。
- macOS 上的 API Key 保存在登录钥匙串；更新应用不会主动清空密钥。
- 使用云端字幕识别时，音频会发送给所选识别服务。
- 字幕校对、翻译和助手请求会发送相关字幕文字与编辑上下文给你选择的模型。助手不会把整个录屏上传给文本模型。
- 封面生图会发送图片描述给图片服务商。模型服务可能收费，费用与额度由服务商决定。
- 使用本地模型仍可能需要先下载模型文件；ACP 服务是否联网取决于所连接的助手。

## 当前边界

- 通用字幕改写一次使用最多 80 条字幕的上下文；长视频需要分批处理。明确的关键词查找替换会在本地搜索全部字幕。
- 「去口头禅」默认处理字幕显示，不自动剪除语音。只有明确要求剪掉对应语音 / 视频并审阅方案，才会执行媒体裁剪。
- AI 可能改错专有名词、语气或翻译，请在应用和导出前审阅。
- 配音质量也取决于麦克风、输入电平和环境；增益调整不能恢复原始录音中缺失的细节。
- 本项目仍在持续迭代。重要项目建议保留原始媒体与备份。

## 开发与验证

灵录基于 [Cap](https://github.com/CapSoftware/Cap)，桌面界面使用 Rust + GPUI，媒体管线使用项目中的录制、渲染和导出 crates。

<details>
<summary>在 macOS 上从源码构建</summary>

需要 macOS、Xcode Command Line Tools、Rust、Bun 及项目的原生媒体依赖。桌面应用拥有独立 Cargo workspace。首次准备会下载原生依赖及打过补丁的 GPUI 源码。

```bash
git clone https://github.com/joeseesun/capwise.git
cd capwise
bun install
bun run cap-setup
bash scripts/prepare-gpui-dependency.sh
cd apps/desktop-gpui
cargo build --bin cap-gpui
```

详细说明见 [桌面开发文档](apps/desktop-gpui/README.md)；分发签名、公证和更新包流程见 [发布文档](apps/desktop-gpui/docs/release.md)。开发环境安装不等于已公证的分发包。

</details>

验证重点包括：修改方案的范围校验、字幕时间保留、撤销恢复、模型接入，以及安装包签名。每个版本的实际验证结果与已知限制写在 [Release 说明](https://github.com/joeseesun/capwise/releases) 中。

## 反馈与来源

遇到问题请提交 [Issue](https://github.com/joeseesun/capwise/issues)，附上应用版本、操作系统版本、处理器架构和复现步骤。**请勿上传 API Key 或未经处理的私人录屏。**

- 基于 Cap，保留上游版权与许可；主要代码为 AGPLv3，部分录制与相机 crates 为 MIT，详见 [LICENSE](LICENSE)。
- 助手交互参考 [Qiaomu Agent](https://github.com/joeseesun/Qiaomu-agent)，在原生 GPUI 界面中实现。
- 图标使用项目已有图标与 [Lucide](https://lucide.dev/) 风格资源；字体、媒体与第三方组件遵循各自许可。
- 随附配乐的来源记录见 [音乐说明](apps/desktop-gpui/assets/music/NOTICE.md)。

由 [向阳乔木](https://qiaomu.ai) 维护 · [博客](https://blog.qiaomu.ai) · [乔木推荐](https://tuijian.qiaomu.ai) · [X @vista8](https://x.com/vista8) · [GitHub](https://github.com/joeseesun) · 公众号「向阳乔木推荐看」

---

<a id="english"></a>

## English

**Capwise (灵录)** is a free, open-source screen recorder and video editor for Windows, macOS and Linux. Record a tutorial, edit by transcript, add bilingual captions and narration, and export a finished video from one local project.

### Install

[Choose a download](https://capwise.qiaomu.ai/#download) or use the [package table](#下载) above.

- **Windows x64** · Run the preview installer (.exe). It may be unsigned. Check the release asset and SHA-256 before opening it.
- **macOS** · Choose the stable Apple Silicon release (macOS 13.3+) or the Intel preview. Open the DMG and drag Capwise to Applications. On Apple Silicon you can also use `brew install --cask joeseesun/tap/capwise`.
- **Linux x64** · Open the preview .deb in your Debian or Ubuntu package installer.

Preview features vary by platform. See the [release notes](https://github.com/joeseesun/capwise/releases) for individual builds. Try the [editable 24-second demo project](https://capwise.qiaomu.ai/downloads/capwise-demo.zip?v=voice-1213) without configuring an AI provider. The screenshots above show the macOS editor. The project contains a wallpaper tutorial, a synthetic Mandarin narration, seven bilingual captions, four automatic zooms and a separate music track. Review and apply three filler-word cuts to shorten the timeline from 24 to 21.17 seconds.

Core recording and editing do not require a cloud account. Optional AI features use your own model providers or installed ACP agents. Configure speech recognition, text generation, and image generation separately in Settings → AI Models.

### Highlights

- Record a screen, window or region with a freely draggable controls bar (per-display position memory), or annotate a screenshot. Present with a camera or a 2.5D avatar with on-device face tracking and lip sync.
- Zoom into clicks automatically. Configure a model and a preset to transcribe, proofread (with proper-noun protection) and translate captions after recording. Hide filler words in captions or review smart rough cuts with before/after audition playback.
- Use the [CLI](https://capwise.qiaomu.ai/#cli) to validate projects, extract bilingual SRT files and batch export MP4 videos.
- Record narration in sync with playback, browse the [music library](https://capwise.qiaomu.ai/music/), animate overlays with keyframes and mask private details.
- Redesigned 3-tab Cover Studio (**Templates / Background / Layers**) with 12 clean studio silk backdrops, 8 curated 60-30-10 palettes, Unsplash/Pixabay stock search, video frames & AI backgrounds, automatic dark/light text contrast, direct color & auto-fit font size controls, and a 1-click YouTube/Bilibili/Xiaohongshu/WeChat safe-zone toggle.
- Native Rust + GPUI editor with timeline markers, 3D shots, keystroke overlays and MP4, GIF, SRT and VTT export.
- Separate content, translation, and style workspaces with instant right-sidebar caption editing and independent original/translated subtitle styling.
- An editing assistant that proposes changes for review before applying them, with undo support.
- In-assistant cover generation and application, editable titles and cover duration (1 second for a new cover).
- Shared thumbnail-based assets, searchable Emoji/Lucide stickers, and an editable teleprompter.
- Searchable model selection and local ACP connections.
- Quick actions with task-specific instructions, plus a local SKILL.md picker and import. Only the selected skill body is sent; scripts and referenced files are not run automatically.

### Privacy, costs, and limits

Projects remain local. Cloud transcription sends audio to the selected service; AI text features send relevant text and editing context. Cover generation sends the image description. API keys are stored in the macOS login Keychain. Provider charges may apply.

General AI rewrites use up to 80 captions of context per request; explicit keyword search/replacement searches the complete caption list locally. Filler hiding changes the displayed text. Explicit speech/video removal is a separate operation and must be reviewed. Image generation directly calls your configured provider and applies a cover, with edit and undo controls; provider charges may apply. Always review AI output. ACP integrations require their own installation and login; the in-app agent does not receive filesystem or terminal permissions.

See the [desktop development guide](apps/desktop-gpui/README.md), [release notes](https://github.com/joeseesun/capwise/releases), and [license](LICENSE). Capwise retains Cap's upstream licensing: primarily AGPLv3, with MIT and third-party exceptions as documented. [Report a bug](https://github.com/joeseesun/capwise/issues) without including credentials or private recordings.
