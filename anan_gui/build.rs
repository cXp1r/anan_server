use std::{env, fs, io, path::Path};

fn main() -> io::Result<()> {
    let manifest_dir =
        env::var("CARGO_MANIFEST_DIR").expect("Cargo did not set CARGO_MANIFEST_DIR");
    let source = Path::new(&manifest_dir).join("../assets");
    println!("cargo:rerun-if-changed={}", source.display());
    if !source.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "workspace assets directory is missing; expected {}",
                source.display()
            ),
        ));
    }

    let output_directory = env::var_os("OUT_DIR")
        .and_then(|path| Path::new(&path).ancestors().nth(3).map(Path::to_path_buf))
        .expect("Cargo did not provide a usable OUT_DIR");
    copy_directory(&source, &output_directory.join("assets"))
}

fn copy_directory(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;

    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination_path = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_directory(&entry.path(), &destination_path)?;
        } else {
            fs::copy(entry.path(), destination_path)?;
        }
    }

    Ok(())
}
