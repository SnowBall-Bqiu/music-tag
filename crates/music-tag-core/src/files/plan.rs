//! The same move description is shown to the user and checked again while
//! the files are held open. A plan is a consistency check, not authorization.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Component};

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct RenameItem {
    pub from: String,
    pub to: String,
    source_version: String,
    include_sidecars: bool,
    destination_root: Option<String>,
    sidecars: Vec<Companion>,
    #[serde(default)]
    plan_id: String,
}
#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Companion {
    from: String,
    to: String,
    source_version: String,
}

fn stale(path: &str) -> Error {
    Error::new(
        "stale_preview",
        format!("音频、旁挂文件或目标已变化，请重新预览：{path}"),
    )
}
pub(super) fn validate_source(path: &Path, audio: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file()
        || (audio
            && !EXTENSIONS.iter().any(|ext| {
                path.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            }))
    {
        return Err(Error::new(
            "rename",
            format!("请选择支持的普通音频文件：{}", display(path)),
        ));
    }
    if meta.permissions().readonly() {
        return Err(Error::new(
            "readonly",
            format!("文件是只读的：{}", display(path)),
        ));
    }
    Ok(())
}
fn stem_key(path: &Path) -> String {
    store::normalized_key(&path.with_extension(""))
}
pub(super) fn rename_moves(
    from: &Path,
    to: &Path,
    include_sidecars: bool,
) -> Result<Vec<(PathBuf, PathBuf)>> {
    validate_source(from, true)?;
    let mut moves = vec![(from.to_owned(), to.to_owned())];
    if !include_sidecars || from == to {
        return Ok(moves);
    }
    let stem = stem_key(from);
    let mut sides = BTreeMap::new();
    let mut other_audio = false;
    for entry in fs::read_dir(
        from.parent()
            .ok_or_else(|| Error::new("path", "文件缺少父目录"))?,
    )? {
        let path = entry?.path();
        if stem_key(&path) != stem {
            continue;
        }
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext_lower = ext.to_ascii_lowercase();
        if EXTENSIONS.contains(&ext_lower.as_str())
            && store::normalized_key(&path) != store::normalized_key(from)
            && path.is_file()
        {
            other_audio = true;
        }
        if !sidecar_extensions().any(|e| e == ext_lower) {
            continue;
        }
        validate_source(&path, false)?;
        let next = to.with_extension(ext);
        if sides.insert(ext_lower, (path, next)).is_some() {
            return Err(Error::new(
                "rename_conflict",
                "同名旁挂文件有多个大小写版本，请先确认要保留的文件或关闭同步旁挂",
            ));
        }
    }
    if other_audio && !sides.is_empty() {
        return Err(Error::new(
            "rename_conflict",
            "多首音频共享旁挂文件，请关闭同步旁挂或先分别保存副本",
        ));
    }
    moves.extend(sides.into_values().filter(|(a, b)| a != b));
    Ok(moves)
}

fn safe_parent(root: &Path, parent: &Path, create: bool) -> Result<()> {
    let outside = || {
        Error::new(
            "path",
            "整理目标必须在预览选择的目录内，且不能通过链接重定向",
        )
    };
    if !root.is_absolute() || normalized(root)? != root || !root.is_dir() {
        return Err(outside());
    }
    let mut current = root.to_owned();
    for part in parent
        .strip_prefix(root)
        .map_err(|_| outside())?
        .components()
    {
        let Component::Normal(name) = part else {
            return Err(outside());
        };
        current.push(name);
        if !current.try_exists()? {
            if !create {
                continue;
            }
            fs::create_dir(&current)?;
        }
        if !current.is_dir() || normalized(&current)? != current {
            return Err(outside());
        }
    }
    Ok(())
}

pub(crate) fn move_preview(
    from: &Path,
    to: &Path,
    include: bool,
    destination: Option<&Path>,
    version: &str,
) -> Result<Value> {
    let from = normalized(from)?;
    let name = to.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    let parent = to
        .parent()
        .ok_or_else(|| Error::new("path", "目标目录缺失"))?;
    let root = destination.map(normalized).transpose()?;
    if let Some(root) = &root {
        safe_parent(root, parent, false)?
    } else if from.parent() != Some(parent) {
        return Err(Error::new("rename", "重命名仅允许在原文件所在目录进行"));
    }
    if name.is_empty()
        || name.chars().any(invalid_filename_char)
        || reserved_filename(name)
        || (cfg!(windows) && (name.ends_with([' ', '.']) || name.encode_utf16().count() > 255))
        || (cfg!(unix) && name.len() > 255)
        || !from
            .extension()
            .unwrap_or_default()
            .eq_ignore_ascii_case(to.extension().unwrap_or_default())
    {
        return Err(Error::new("pattern", "目标文件名无效或未保留音频扩展名"));
    }
    let moves = rename_moves(&from, to, include)?;
    let sidecars = moves
        .iter()
        .skip(1)
        .map(|(source, target)| {
            Ok(Companion {
                from: display(source),
                to: display(target),
                source_version: preview_version(source)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if preview_version(&from)? != version {
        return Err(stale(&display(&from)));
    }
    let mut item = RenameItem {
        from: display(&from),
        to: display(to),
        source_version: version.to_owned(),
        include_sidecars: include,
        destination_root: root.as_deref().map(display),
        sidecars,
        plan_id: String::new(),
    };
    item.plan_id = item.id()?;
    let mut value = serde_json::to_value(&item)?;
    value["undo_supported"] = json!(destination.is_none());
    let error = rename_conflict(&moves, &HashSet::new());
    value["exists"] = json!(error.is_some());
    if let Some(error) = error {
        value["error"] = json!(error);
    }
    Ok(value)
}

pub(crate) fn manual_rename_preview(raw: &Path, name: &str, include: bool) -> Result<Value> {
    let path = normalized(raw)?;
    if name.is_empty()
        || Path::new(name).file_name() != Some(name.as_ref())
        || name.chars().any(invalid_filename_char)
    {
        return Err(Error::new("rename", "请输入有效的目标文件名"));
    }
    read_summary(&path)?;
    Ok(json!([move_preview(
        &path,
        &path.with_file_name(name),
        include,
        None,
        &preview_version(&path)?
    )?]))
}

impl RenameItem {
    fn id(&self) -> Result<String> {
        let data = serde_json::to_vec(&(
            &self.from,
            &self.to,
            &self.source_version,
            self.include_sidecars,
            &self.destination_root,
            &self.sidecars,
        ))?;
        Ok(format!("{:x}", Sha256::digest(data)))
    }
    fn entries(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        std::iter::once((
            self.from.as_str(),
            self.to.as_str(),
            self.source_version.as_str(),
        ))
        .chain(
            self.sidecars
                .iter()
                .map(|s| (s.from.as_str(), s.to.as_str(), s.source_version.as_str())),
        )
    }
    pub(super) fn ensure_parent(&self, requested_parent: &Path) -> Result<()> {
        let root = self
            .destination_root
            .as_deref()
            .ok_or_else(|| stale(&self.from))?;
        let canonical = normalized(Path::new(root))?;
        if display(&canonical) != root {
            return Err(stale(&self.from));
        }
        // Normalize the spelling of the root on Windows, but never clean away
        // '..' components inside the requested path.
        let relative = requested_parent
            .strip_prefix(root)
            .map_err(|_| stale(&self.from))?;
        safe_parent(&canonical, &canonical.join(relative), true)
    }
    pub(super) fn sidecar_receipts(&self) -> Vec<Value> {
        self.sidecars
            .iter()
            .map(|s| json!({"from":s.from,"path":s.to}))
            .collect()
    }
    pub(super) fn verify_sources(&self, moves: &[(PathBuf, PathBuf)]) -> Result<()> {
        if self.sidecars.len() + 1 != moves.len() {
            return Err(stale(&self.from));
        }
        for ((source, target), (from, to, version)) in moves.iter().zip(self.entries()) {
            if display(source) != from
                || display(target) != to
                || preview_version(source)? != version
            {
                return Err(stale(from));
            }
        }
        Ok(())
    }
    pub(super) fn check_selected(items: &[Self], include: bool, organize: bool) -> Result<()> {
        let mut inputs = HashSet::new();
        let mut outputs = HashSet::new();
        for item in items {
            if item.id()? != item.plan_id
                || item.include_sidecars != include
                || item.destination_root.is_some() != organize
            {
                return Err(stale(&item.from));
            }
            for (from, to, _) in item.entries() {
                if !inputs.insert(store::path_key(from)) || !outputs.insert(store::path_key(to)) {
                    return Err(Error::new(
                        "rename_conflict",
                        "选中的文件或旁挂存在重复路径，请重新预览并调整勾选",
                    ));
                }
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn fixture(from: &Path, to: &Path) -> Self {
        let from = normalized(from).unwrap();
        let to = from.with_file_name(to.file_name().unwrap());
        serde_json::from_value(
            move_preview(&from, &to, true, None, &preview_version(&from).unwrap()).unwrap(),
        )
        .unwrap()
    }
}

pub(crate) fn mark_collisions(rows: &mut [Value]) {
    let mut owners = HashMap::new();
    let mut conflicts = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        for part in std::iter::once(row).chain(row["sidecars"].as_array().into_iter().flatten()) {
            let Some(target) = part["to"].as_str().filter(|v| !v.is_empty()) else {
                continue;
            };
            if let Some(previous) = owners.insert(store::path_key(target), idx) {
                let msg = format!("多个文件使用同一目标，请修改模板或启用自动编号：{target}");
                conflicts.push((previous, msg.clone()));
                conflicts.push((idx, msg));
            }
        }
    }
    for (idx, message) in conflicts {
        rows[idx]["error"] = json!(message)
    }
}
