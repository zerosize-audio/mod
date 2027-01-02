//! `cargo xtask bundle xmod --release` builds the plugin into `target/bundled`, and `bundle-universal` for both kinds of
//! Macs.

use std::path::Path;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod au;

const TARGETS: [&str; 2] = ["x86_64-apple-darwin", "aarch64-apple-darwin"];

fn main() -> nice_plug_xtask::Result<()> {
    // Not through `nice_plug_xtask::main`: it goes to the outermost folder with a Cargo.toml, which is the SDK's.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace");
    std::env::set_current_dir(root)?;
    let mut args = std::env::args().skip(1);
    let (command, package) = (args.next(), args.next());
    let (Some(command @ ("bundle" | "bundle-universal")), Some(package)) = (command.as_deref(), package) else {
        eprintln!("cargo xtask bundle|bundle-universal xmod [--release] [other arguments of cargo build]");
        std::process::exit(2);
    };
    let (is_universal, args): (bool, Vec<String>) = (command == "bundle-universal", args.collect());
    let packages = [package];
    if is_universal {
        for target in TARGETS {
            let args: Vec<String> = args.iter().cloned().chain([format!("--target={target}")]).collect();
            nice_plug_xtask::build(&packages, &args)?;
        }
    } else {
        nice_plug_xtask::build(&packages, &args)?;
    }
    nice_plug_xtask::bundle(Path::new("target"), &packages[0], &args, is_universal)?;
    #[cfg(target_os = "macos")]
    au::write()?;
    Ok(())
}
