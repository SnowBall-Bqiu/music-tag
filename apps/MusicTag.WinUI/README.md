# MusicTag WinUI 3

Windows 桌面薄界面：.NET 10、原生 WinUI 3 XAML、Windows App SDK 1.8 稳定分支、CommunityToolkit.Mvvm。音频、文件变更、在线资料和持久化均通过 Rust 核心执行。

开发预览（仅构建和启动界面，不执行测试）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/dev.ps1
```

脚本监视本目录的 C#、XAML、项目文件、manifest 及 JSON/RESW 本地化资源，跳过构建和包缓存目录。保存后自动编译并重启原生窗口；遇到未保存编辑的关闭确认时等待处理，不会强杀进程。这是自动重启预览，不能保持临时编辑状态。已有构建时可传 `-NoInitialBuild`；独立输出可用 `-PreviewDirectory apps/MusicTag.WinUI/.build/preview`。日志在仓库 `.build/dev/`。Rust 核心和 TagLib 桥需要先构建，脚本会自动复制它们到界面输出目录。

真正保持窗口状态的 XAML Hot Reload 使用完整 Visual Studio 打开本 csproj，选择 Debug / x64 后 F5 调试；需要启用 Debugging / XAML Hot Reload。Build Tools 本身不提供这套调试界面服务。

当前预览中已有未保存编辑时，可传 `-RebuildWhenClosed` 保留现有窗口，并在其正常关闭后自动构建和重新打开；不会替用户保存或丢弃编辑。

```powershell
dotnet build apps/MusicTag.WinUI/MusicTag.WinUI.csproj -c Debug -p:Platform=x64
dotnet publish apps/MusicTag.WinUI/MusicTag.WinUI.csproj -c Release -p:Platform=x64 -o dist/MusicTag
```

需要 .NET 10 SDK 和 Windows 10 SDK（19041 或更新）。界面采用 unpackaged / self-contained 部署；将构建出的 `music_tag_core.dll`、TagLib C ABI 桥与其运行库复制到发布目录后启动 `MusicTag.WinUI.exe`。不依赖系统安装的 .NET 运行时。

核心边界：`mt_execute(const char* utf8_json) -> char*`、`mt_free(char*)`。每次返回的指针都在 `finally` 中释放。业务原生调用在 `Task.Run` 中执行并串行进入核心；取消及只读进度查询独立进入，避免等待正在执行的调用。界面线程更新绑定状态；系统选择器在专用 STA 线程上执行。图片 JSON 使用数字数组，避免 .NET 默认将 `byte[]` 写成 Base64 的不兼容。

编辑语义：字段默认为“保留”；输入后变为“写入”；“清空”发送 `null`。多选时不同原值不互相覆盖。封面在实际编辑后才提交。保存动作由核心先创建备份；失败按文件显示。在线搜索资料先填入编辑区，用户检查后保存。

音乐列表只存在于当前会话。启动后请手动添加文件、文件夹或拖入音乐；文件夹只在这次添加时展开。“重新读取”仅重新读取当前列表中的精确文件。音乐来源目录管理、持久目录列表、启动自动恢复和旧 `.dat` 目录导入已删除；在线标签资料来源与字段优先级独立保留。
