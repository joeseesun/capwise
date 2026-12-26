# 桌面编辑器媒体与应用更新

> L2 | Parent: ../../../AGENTS.md

`editor_audio.rs` 提供配乐和音频导入，在配音录制期间暂停素材试听。
`editor_ai_voice.rs` 基于豆包语音合成 2.0 按字幕时间轴试听、合成、缓存、智能变速对齐并一键替换或恢复原声。
`editor_window.rs` 提供工程时间线和配音侧栏的预览通道。
`app_windows.rs` 按播放请求标记引擎停止事件。
`main_window.rs` 在 Windows 上限时等待麦克风与磁盘检查。
`editor_voiceover.rs` 确定配音目标，停止后按测得电平写入可撤销的音频片段。
`editor_timeline.rs` 按工程时间绘制正在录制的波形。
`editor_voiceover/` 同步录制，在检查器上方提供配音控件。
`editor_panels.rs` 在音频属性中提供已有配音的重录入口。
`voiceover_recording.rs` 按预览时钟采样，保留可恢复素材并计算配音增益。
`online_music.rs` 读取官网目录、筛选曲目并验证下载前后的文件身份。
`updates.rs` 从选区到录制结束延后自动更新提示。安装重启前保存工程。
`macos_update.rs` 等待旧进程结束，持单实例锁执行安装。
`installer.rs` 验签下载，重建增量包并替换应用。
`single_instance.rs` 在启动与安装之间共享单实例锁。
`main.rs` 在启动桌面界面前分流安装进程。
`menus.rs` 保存待写入的编辑，再请求应用退出。
`platform.rs` 接入原生退出回调，支持撤回退出授权。
`settings_window.rs` 显示检查更新和重启入口。

[PROTOCOL]: Update this header on change, then check AGENTS.md
