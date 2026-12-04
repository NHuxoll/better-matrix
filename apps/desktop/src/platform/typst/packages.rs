//! Downloads versioned packages into an app cache, separate from the snippet's project root.

use std::any::Any;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use reqwest::blocking::Client;
use typst::diag::{FileError, FileResult, PackageError, PackageResult};
use typst::foundations::Bytes;
use typst::syntax::package::PackageSpec;
use typst::syntax::{FileId, VirtualRoot};
use typst_kit::downloader::Downloader;
use typst_kit::files::{FileLoader, FsRoot};
use typst_kit::packages::{FsPackages, UniversePackages};

const MAX_DOWNLOAD_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PACKAGE_ENTRIES: usize = 4096;

pub(super) struct PackageFiles {
    cache: Option<FsPackages>,
    universe: UniversePackages,
}

impl PackageFiles {
    pub fn new(cache: Option<&Path>) -> Self {
        Self { cache: cache.map(FsPackages::new), universe: UniversePackages::new(RegistryDownloader) }
    }

    fn obtain(&self, cache: &FsPackages, spec: &PackageSpec) -> PackageResult<FsRoot> {
        if let Some(root) = cache.obtain(spec) {
            return Ok(root);
        }

        let mut archive = self.universe.package(spec)?;
        // Stage extraction and publish the directory only after all of its entries are valid.
        let result = cache.store(spec, |directory| {
            let mut size = 0u64;
            for (index, entry) in archive.entries().map_err(malformed)?.enumerate() {
                let mut entry = entry.map_err(malformed)?;
                size = size.saturating_add(entry.size());
                if index >= MAX_PACKAGE_ENTRIES || size > MAX_PACKAGE_BYTES {
                    return Err(PackageError::MalformedArchive(Some("package exceeds the extraction limit".into())));
                }
                let kind = entry.header().entry_type();
                if !(kind.is_file() || kind.is_dir()) || !entry.unpack_in(directory).map_err(malformed)? {
                    return Err(PackageError::MalformedArchive(Some("unsupported package archive entry".into())));
                }
            }
            if !directory.join("typst.toml").is_file() {
                return Err(PackageError::MalformedArchive(Some("package manifest is missing".into())));
            }
            Ok(())
        });
        if let Some(root) = cache.obtain(spec) {
            return Ok(root);
        }
        result?;
        Err(PackageError::NotFound(spec.clone()))
    }
}

impl FileLoader for PackageFiles {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        let (Some(cache), VirtualRoot::Package(spec)) = (&self.cache, id.root()) else {
            return Err(FileError::AccessDenied);
        };
        if spec.namespace != UniversePackages::NAMESPACE {
            return Err(PackageError::NotFound(spec.clone()).into());
        }

        let root = self.obtain(cache, spec)?;
        let path = root.resolve(id.vpath())?;
        let canonical = |path: &Path| fs::canonicalize(path).map_err(|error| FileError::from_io(error, path));
        let directory = canonical(root.path())?;
        let real_path = canonical(&path)?;
        // An existing cache may have been modified while the app was closed.
        if !directory.starts_with(canonical(cache.path())?) || !real_path.starts_with(&directory) {
            return Err(FileError::AccessDenied);
        }
        let io_error = |error| FileError::from_io(error, &path);
        let meta = fs::metadata(&real_path).map_err(io_error)?;
        if meta.is_dir() {
            return Err(FileError::IsDirectory);
        }
        if !meta.is_file() || meta.len() > MAX_PACKAGE_BYTES {
            return Err(FileError::AccessDenied);
        }
        fs::read(real_path).map(Bytes::new).map_err(io_error)
    }
}

fn malformed(error: io::Error) -> PackageError {
    PackageError::MalformedArchive(Some(error.to_string().into()))
}

struct RegistryDownloader;

static HTTP: LazyLock<Result<Client, reqwest::Error>> = LazyLock::new(|| {
    Client::builder()
        .user_agent(concat!("Better Matrix/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
});

impl Downloader for RegistryDownloader {
    fn stream(&self, _: &dyn Any, url: &str) -> io::Result<(Option<usize>, Box<dyn Read>)> {
        let client = HTTP.as_ref().map_err(|error| io::Error::other(error.to_string()))?;
        let response = client.get(url).send().map_err(io::Error::other)?;
        match response.status() {
            reqwest::StatusCode::NOT_FOUND => return Err(io::ErrorKind::NotFound.into()),
            status if !status.is_success() => return Err(io::Error::other(format!("HTTP {status}"))),
            _ => {}
        }
        if response.content_length().is_some_and(|size| size > MAX_DOWNLOAD_BYTES) {
            return Err(io::Error::other("package download exceeds the size limit"));
        }
        Ok((None, Box::new(response.take(MAX_DOWNLOAD_BYTES + 1))))
    }

    fn download(&self, key: &dyn Any, url: &str) -> io::Result<Vec<u8>> {
        let (_, mut reader) = self.stream(key, url)?;
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
            return Err(io::Error::other("package download exceeds the size limit"));
        }
        Ok(bytes)
    }
}
