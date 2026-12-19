use std::{
    fs::{DirBuilder, File},
    io::{self, BufWriter, Write},
    os::unix::fs::DirBuilderExt,
    path::Path,
};
use tempfile::NamedTempFile;

pub(crate) fn write<E: Into<io::Error>>(
    path: &Path,
    directory_mode: u32,
    buffer_size: usize,
    encode: impl FnOnce(&mut BufWriter<&mut File>) -> Result<(), E>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    DirBuilder::new()
        .recursive(true)
        .mode(directory_mode)
        .create(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    {
        let mut writer = BufWriter::with_capacity(buffer_size, temp.as_file_mut());
        encode(&mut writer).map_err(Into::into)?;
        writer.flush()?;
    }
    temp.persist(path)?;
    Ok(())
}
