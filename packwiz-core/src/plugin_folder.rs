//! The plugin's own folder in an instance. Of the files that are not content, the launcher lets
//! the plugin read only the ones in it.

use crate::{Result, host::Host};

/// The path of the folder from the folder of the instance, as the host takes the paths of
/// instance files.
///
/// The host names the folder only by its full plugin-side path. The path is computed, as the id of
/// the plugin and the layout of `.metadata` are the launcher's to change.
pub fn plugin_folder(host: &dyn Host, instance_id: &str) -> Result<String> {
    let instance_dir = host.instance_dir(instance_id)?;
    let plugin_dir = host.instance_plugin_dir(instance_id)?;

    // The `/` is stripped on its own: without it an instance `a` would look like a prefix of an
    // instance `ab`, and the relative path would silently point elsewhere.
    plugin_dir
        .strip_prefix(instance_dir.as_str())
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            format!("Plugin directory {plugin_dir} is not inside instance directory {instance_dir}")
                .into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{FakeHost, INSTANCE};

    #[test]
    fn should_refuse_a_plugin_folder_outside_the_instance() {
        for dir in ["/instances/one-more/plugin", "/instances/one", "/plugin"] {
            let host = FakeHost {
                plugin_dir: dir.to_owned(),
                ..FakeHost::default()
            };

            let error = plugin_folder(&host, INSTANCE).unwrap_err().to_string();
            assert!(
                error.contains("is not inside instance directory"),
                "{error}"
            );
        }
    }
}
