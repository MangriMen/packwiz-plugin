//! Paths inside a pack.

/// The `path` a file of the pack names, from the folder of the pack. `from` is the path of that
/// file, and `path` starts in its folder.
///
/// It is read the way `packwiz-installer` does, as its record has the files under such paths. None
/// leads out of the pack.
pub fn resolve(from: &str, path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = match from.rsplit_once('/') {
        Some((folder, _)) if !path.starts_with('/') => format!("{folder}/{path}"),
        _ => path,
    };

    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_resolve_a_path_as_the_installer_does() {
        for (from, path, resolved) in [
            ("index.toml", "mods/lib.pw.toml", "mods/lib.pw.toml"),
            ("mods/lib.pw.toml", "lib.jar", "mods/lib.jar"),
            ("mods/lib.pw.toml", "../config/a.txt", "config/a.txt"),
            ("mods/lib.pw.toml", "/config/a.txt", "config/a.txt"),
            (
                "sub/index.toml",
                r"mods\.\lib.pw.toml",
                "sub/mods/lib.pw.toml",
            ),
            ("index.toml", "../../a//b", "a/b"),
        ] {
            assert_eq!(resolve(from, path), resolved, "{from} {path}");
        }
    }
}
