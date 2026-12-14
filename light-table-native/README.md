# LIGHT TABLE 2.0 (Native GPU Edition)

基于 **Rust + `egui`/`glow` (OpenGL) + 进程内 `libmpv` Render API** 重构的单画布原生桌面检片台。

## 核心特性与升级

- **零拷贝单画布 GPU 合成**：通过 `mpv_render_context` 直接把硬件解码（D3D11VA / NVDEC）后的视频渲染进 OpenGL FBO 纹理，彻底根除旧版 `--wid` 原生子窗口遮挡 UI、弹窗挖洞、拖动闪烁等问题。
- **单进程极速冷启动**：告别 ~200MB 的 Chromium/Electron 运行时与命名管道 JSON IPC，主程序仅数 MB，双击冷启动 `< 150ms`。
- **专业多模式对比**：除左右双屏并排外，新增同画布 **A/B 滑块卷帘擦除（Wipe）** 与 **洋葱皮透明度叠化（Onion）**，支持帧级同步。
- **视频胶片条真实缩略图 + 放大镜**：后台线程利用 `libmpv` 内存渲染（`sw`）抽取胶片条缩略图与悬停预览（Loupe），**全程零临时文件落盘**，不受本机终端加密软件（`%TSD-Header`）干扰。
- **扩展序列帧格式与共享盘直读**：原生支持 PNG / JPG / WebP / BMP / GIF / TIFF / TGA / **OpenEXR** / HDR，文件名自然排序，Win32 宽字符直读 `\\server\share` UNC 共享盘。

## 目录结构

```text
light-table-native/
  Cargo.toml          依赖配置（eframe + glow + image + libloading + rfd）
  build.rs            嵌入 Windows 程序图标与版本元数据
  assets/icon.ico     应用图标
  src/
    main.rs           无边框窗口初始化与命令行文件打开支持
    mpv_sys.rs        libmpv-2.dll 动态符号加载与纯内存缩略图抽取
    mpv_gl.rs         OpenGL FBO 零拷贝视频渲染器与异步事件唤醒
    source.rs         序列帧 LRU 预取缓存、自然排序与异步解码线程
    demo.rs           内置 96 帧《潮汐》程序化样片生成器
    theme.rs          工业暗房配色与时间码格式化
    app.rs            顶栏、片门、A/B 对比、对数缩放轨与齿孔胶片条界面
```

## 云端自动打包（GitHub Actions）

仓库已配置 [`.github/workflows/build-light-table-native.yml`](../.github/workflows/build-light-table-native.yml)：

1. 自动编译 `LightTable.exe`（Release LTO 优化，无控制台窗口，内嵌图标）。
2. 自动拉取最新 64 位 `libmpv-2.dll` 并与 `LightTable.exe` 组装为开箱即用的便携包 **`LightTable_Native_Portable_x64.zip`**。
3. 每次推送代码到 `light-table-native/` 或在 GitHub Actions 页面点击 **Run workflow** 均可直接下载成品包；勾选 `publish_release` 还会自动发布到仓库 Releases。

## 本地编译（可选）

如果本机已安装 Rust 工具链：

```powershell
cd light-table-native
cargo build --release
```

将 `libmpv-2.dll` 放到 `target\release\LightTable.exe` 同级目录即可直接运行。
