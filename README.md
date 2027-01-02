# Packwiz plugin for Aether

Imports and updates [packwiz](https://packwiz.infra.link) modpacks in the
[Aether](https://github.com/MangriMen/aether) launcher. The importer takes the URL or the file
of a `pack.toml`; the updater runs `packwiz-installer` (through its bootstrap jar, pinned by
sha256) in the instance, before every launch when the instance's settings ask for it.

When the pack moves to another Minecraft version or another mod loader, a launch does not update
it: the launcher offers the update, and moves the instance to the new game once the mods are in.
The same goes for an instance whose Minecraft version or mod loader you changed yourself: an update
takes it back to the game of the pack.

## Optional mods

The launcher asks which of the pack's optional mods to take, and shows them again at any time on the
card of the pack; the installer opens no window of its own. The choice is kept from one version of
the pack to the next. An update before a launch does not stop to ask: it takes the new optional mods
the pack has on by default, and the launcher then offers to choose.

Nothing is installed while the plugin cannot read the file of even one new mod: it may be an
optional one, and the installer would take it and all the others without asking.

Some mods of CurseForge may be downloaded only by hand. The launcher then lists them with their
pages and the folders they belong in.

## Instances of an older plugin

What the installer put into an instance is recorded in `packwiz.json`. The plugins for API `0.5`
left that file in the folder of the instance, which Aether no longer opens to plugins. Such an
instance is not updated until you move the file:

1. Open the folder of the instance.
2. Move `packwiz.json` from it to `.metadata/plugins/packwiz/`, next to `packwiz.toml`.
3. Update the pack.

Without the record the installer would take the update for a new installation, and leave the old
version of every mod next to the new one. If there is no `packwiz.json` in the folder of the
instance, the pack was never fully installed: import it again. Do the same when the plugin says that
it failed to parse the file.

## Plugin API

Built for plugin API `0.6` with `aether-core-plugin-pdk`, which re-exports the API as
`aether_core_plugin_pdk::api`. The API is described in the launcher's
[`packages/aether-core-plugin-api/README.md`](https://github.com/MangriMen/aether/blob/main/packages/aether-core-plugin-api/README.md).

`[package.metadata.aether-plugin]` of `packwiz/Cargo.toml` holds what goes into the manifest:

* `api_version` → `api.version`, a SemVer requirement checked against the launcher's API version;
* `host_functions` → `api.hostFunctions`, every host function the wasm imports. The launcher
  links only these; `cargo xtask package` fails when the wasm imports one that is not listed and
  warns about one that is listed but not imported.

`Cargo.lock` pins the launcher commit the SDK comes from. `cargo update aether-core-plugin-pdk`
moves it to the latest one.

To build against a local checkout of the launcher, swap the `git = …` of `aether-core-plugin-pdk`
and `aether-core-plugin-api` in the root `Cargo.toml` for the `path` given in the comment above
them.

## Layout

* `packwiz-core`: what the plugin does. It reaches the launcher only through the `Host` trait, so
  its tests run without one.
* `packwiz`: the wasm. It exports the functions the launcher calls and implements `Host` with the
  launcher's host functions.
* `aether-plugin-build`: builds and packages a plugin. Nothing in it is about packwiz: another
  plugin needs only the metadata above and an `xtask` that calls it.
* `xtask`: calls it.

## Building

Needs the `wasm32-wasip1` target (`rustup target add wasm32-wasip1`).

```sh
cargo xtask package   # build, check the wasm, write the manifest and zip it
cargo xtask bundle    # the same without the zip
cargo xtask build     # only the wasm
cargo xtask clean
```

`--id <id>` of `package` and `bundle` makes a copy under another id, to install next to the original.
Both also fail when `capabilities.json` names a handler the wasm does not export.

The tests run with `cargo test --workspace --exclude packwiz`: that crate links only for wasm.

The package is `target/wasm32-wasip1/release/package/packwiz.zip` (the wasm, `manifest.json`
and `capabilities.json`; the unzipped files are in `target/wasm32-wasip1/release/bundle/`).
