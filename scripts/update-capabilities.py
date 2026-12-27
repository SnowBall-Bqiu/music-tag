"""Generate the user-facing capability matrix from the offline CLI schema."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile


def render(schema):
    manifest = schema["capabilities"]
    commands = schema["commands"]
    columns = manifest["columns"]
    extensions = manifest["supported_extensions"]
    names = [c["command"] for c in commands]
    if len(names) != len(set(names)):
        raise ValueError("Duplicate CLI commands")
    ids = {c["key"] for c in columns}
    if len(columns) != len(ids):
        raise ValueError("Duplicate library fields")
    lines = [
        "# Riffden 格式、字段与命令",
        "",
        f"版本 {manifest['version']}，核心 ABI {manifest['abi_version']}，命令目录版本 {schema['schema_version']}。",
        "此页由 `scripts/update-capabilities.py` 读取 `music-tag-cli schema` 生成。"
        "可用 `music-tag-cli schema tags set` 等命令查看参数、枚举、条件、示例与结果字段。",
        "",
        f"## 扫描与选择器支持 {len(extensions)} 个后缀",
        "",
        "、".join("`." + ext + "`" for ext in extensions) + "。",
        "",
        "后缀只决定扫描范围。实际能否读写取决于容器和标签。"
        "用 `tags read` 查看 `capabilities`，用 `tags preview` 查看规范化值、预警和外部文件目标。"
        "TAK 支持 APEv2。MP3 可用 `tags redecode --original-bytes` 预览指定 ID3 字段，"
        "不可恢复的项见 `skipped_fields`。",
        "",
        f"## 列表共 {len(columns)} 列",
        "",
        "`scan --file-field` 另支持 `any` 和 `path`。列表排序和列设置采用同一套键名。",
        "",
        "| 键 | 名称 | 标签键 | 可按此字段筛选 |",
        "| --- | --- | --- | --- |",
    ]
    for col in columns:
        available = "是" if col["key"] in manifest["filter_fields"] else "否"
        lines.append(f"| `{col['key']}` | {col['title']} | {col.get('tag','—')} | {available} |")
    lines.extend(["", "在线资料与自动匹配各自保存以下字段策略。", "",
                  "、".join("`" + field + "`" for field in manifest["online_fields"]) + "。",
                  "", f"## 命令目录共 {len(commands)} 项", "",
                  "Windows 桌面控制需要已启动的会话。独立命令使用显式输入，不能使用当前选区或播放状态。"
                  "自动模式在 Windows 优先连接当前数据目录的桌面实例。",
                  "", "| 命令 | 操作名 | Windows 独立 | Linux 独立 | 影响 |",
                  "| --- | --- | --- | --- | --- |"])
    for c in commands:
        windows = "是" if "headless" in c["execution_modes"] else "否"
        linux = "是" if c["linux_headless"] else "否"
        effects = "、".join(c["side_effects"])
        lines.append(f"| `{c['command']}` | `{c['operation']}` | {windows} | {linux} | {effects} |")
    lines.extend(["", "## 退出状态", "", "| 退出码 | 状态 |", "| --- | --- |"])
    for code in schema["exit_codes"]:
        lines.append(f"| {code['code']} | `{code['status']}` |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    exe = args.cli.resolve(strict=True)
    target = Path(__file__).resolve().parents[1] / "docs" / "capabilities.md"
    with tempfile.TemporaryDirectory() as tmp:
        output = subprocess.check_output([exe, "--data-dir", tmp, "schema"], timeout=20)
        if list(Path(tmp).iterdir()):
            raise SystemExit("Schema discovery must not initialize the data directory")
    schema = json.loads(output)
    text = render(schema.get("data", schema))
    if args.check:
        if target.read_text(encoding="utf-8") != text:
            raise SystemExit("Run scripts/update-capabilities.py with the rebuilt CLI to refresh docs/capabilities.md")
    else:
        target.write_bytes(text.encode("utf-8"))
    print(f"{target.name} matches {exe.name}")


if __name__ == "__main__":
    main()
