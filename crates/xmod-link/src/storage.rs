//! Memory in a mapped file, like `iceoryx2_cal::dynamic_storage::file`, with the same names and bytes. The only difference:
//! no file stays open. The original keeps three open for every board and lane that is read, for every plugin library in
//! a host. Fifty synths then use up all the files that a system lets a program open, and the host cannot load its samples.
//!
//! Made from iceoryx2 0.11.0, Copyright (c) 2025 Contributors to the Eclipse Foundation, MIT OR Apache-2.0.
//! Compare it with the original when iceoryx2 is updated.

#![allow(unsafe_code)]

use std::{
    any::type_name,
    fmt::Debug,
    marker::PhantomData,
    mem::MaybeUninit,
    ptr::{NonNull, addr_of_mut},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

use iceoryx2::prelude::{FileName, FilePath, Path, ZeroCopySend};
use iceoryx2_bb_elementary::package_version::PackageVersion;
use iceoryx2_bb_elementary_traits::testing::abandonable::Abandonable;
use iceoryx2_bb_memory::bump_allocator::BumpAllocator;
use iceoryx2_bb_posix::{
    creation_mode::CreationMode,
    directory::{Directory, DirectoryCreateError},
    file::{AccessMode, File, FileBuilder, FileCreationError, FileOpenError},
    file_descriptor::{FileDescriptor, FileDescriptorBased, FileDescriptorManagement},
    memory_mapping::{MappingBehavior, MappingPermission, MemoryMapping, MemoryMappingBuilder},
    permission::Permission,
};
use iceoryx2_cal::{
    dynamic_storage::{
        DynamicStorage, DynamicStorageBuilder, DynamicStorageCreateError as CreateError,
        DynamicStorageOpenError as OpenError, DynamicStorageOpenOrCreateError as OpenOrCreateError, Initializer,
        dynamic_storage_configuration::DynamicStorageConfiguration,
    },
    named_concept::{
        NamedConcept, NamedConceptBuilder, NamedConceptConfiguration, NamedConceptDoesExistError,
        NamedConceptListError, NamedConceptMgmt, NamedConceptPathHintRemoveError, NamedConceptRemoveError,
    },
};

/// What can be kept in a file.
pub(crate) trait Shareable: Send + Sync + Debug + ZeroCopySend {}
impl<T: Send + Sync + Debug + ZeroCopySend> Shareable for T {}

/// Until the memory is ready, nobody else can open the file.
const UNFINISHED: Permission = Permission::OWNER_WRITE;
const FINISHED: Permission = Permission::OWNER_READ_WRITE;
const FOR_EVERYBODY: Permission =
    FINISHED.const_bitor(Permission::GROUP_READ_WRITE).const_bitor(Permission::OTHERS_READ_WRITE);
const FOLDER: Permission =
    Permission::OWNER_ALL.const_bitor(Permission::GROUP_READ).const_bitor(Permission::GROUP_EXEC);

/// Where a file is, and its name.
#[derive(Debug)]
pub struct Configuration<T> {
    suffix: FileName,
    prefix: FileName,
    path: Path,
    /// Part of the file's name.
    type_name: String,
    data: PhantomData<T>,
}

impl<T> Clone for Configuration<T> {
    fn clone(&self) -> Self {
        let Self { suffix, prefix, path, ref type_name, data } = *self;
        Self { suffix, prefix, path, type_name: type_name.clone(), data }
    }
}

impl<T: Shareable> Default for Configuration<T> {
    fn default() -> Self {
        Self {
            path: Storage::<()>::default_path_hint(),
            suffix: Storage::<()>::default_suffix(),
            prefix: Storage::<()>::default_prefix(),
            type_name: type_name::<T>().to_string(),
            data: PhantomData,
        }
    }
}

impl<T: Shareable> DynamicStorageConfiguration for Configuration<T> {
    fn type_name(&self) -> &str {
        &self.type_name
    }
}

impl<T: Shareable> NamedConceptConfiguration for Configuration<T> {
    fn prefix(mut self, value: &FileName) -> Self {
        self.prefix = *value;
        self
    }

    fn get_prefix(&self) -> &FileName {
        &self.prefix
    }

    fn suffix(mut self, value: &FileName) -> Self {
        self.suffix = *value;
        self
    }

    fn path_hint(mut self, value: &Path) -> Self {
        self.path = *value;
        self
    }

    fn get_suffix(&self) -> &FileName {
        &self.suffix
    }

    fn get_path_hint(&self) -> &Path {
        &self.path
    }

    fn path_for(&self, value: &FileName) -> FilePath {
        self.path_for_with_type(value)
    }

    fn extract_name_from_file(&self, value: &FileName) -> Option<FileName> {
        self.extract_name_from_file_with_type(value)
    }
}

/// What the file holds. The version is written last.
#[repr(C)]
struct Data<T> {
    version: AtomicU64,
    data: MaybeUninit<T>,
}

/// Creates or opens a [`Storage`].
#[derive(Debug)]
pub struct Builder<'builder, T: Shareable> {
    name: FileName,
    supplementary_size: usize,
    has_ownership: bool,
    enable_global_access: bool,
    config: Configuration<T>,
    timeout: Duration,
    initializer: Initializer<'builder, T>,
}

impl<T: Shareable> NamedConceptBuilder<Storage<T>> for Builder<'_, T> {
    fn new(name: &FileName) -> Self {
        Self {
            name: *name,
            supplementary_size: 0,
            has_ownership: true,
            enable_global_access: false,
            config: Configuration::default(),
            timeout: Duration::ZERO,
            initializer: Initializer::new(|_, _| false),
        }
    }

    fn config(mut self, config: &Configuration<T>) -> Self {
        self.config = config.clone();
        self
    }
}

/// Maps a whole file. The mapping stays when the file is closed.
fn map(file: &File, permission: MappingPermission, size: usize) -> Option<MemoryMapping> {
    // SAFETY: the file is open until this returns, and nobody uses the mapping's descriptor after that: it is only
    // needed to create the mapping, and unmapping takes the address.
    let descriptor = unsafe { FileDescriptor::non_owning_new_unchecked(file.file_descriptor().native_handle()) };
    MemoryMappingBuilder::from_file_descriptor(descriptor)
        .mapping_behavior(MappingBehavior::Shared)
        .initial_mapping_permission(permission)
        .size(size)
        .create()
        .ok()
}

impl<T: Shareable> Builder<'_, T> {
    fn storage(&self, path: &FilePath, mapping: MemoryMapping, is_owned: bool) -> Storage<T> {
        Storage { path: *path, mapping, is_owned: AtomicBool::new(is_owned), name: self.name, data: PhantomData }
    }

    fn open_file(&self, mode: AccessMode) -> Result<Storage<T>, OpenError> {
        let path = self.config.path_for(&self.name);
        let started = Instant::now();
        let wait = || {
            let is_over = started.elapsed() >= self.timeout;
            std::thread::sleep(if is_over { Duration::ZERO } else { Duration::from_millis(1) });
            if is_over { Err(OpenError::InitializationNotYetFinalized) } else { Ok(()) }
        };
        let file = loop {
            match FileBuilder::new(&path).open_existing(mode) {
                Ok(file) => break file,
                Err(FileOpenError::FileDoesNotExist) => return Err(OpenError::DoesNotExist),
                Err(FileOpenError::InsufficientPermissions) => wait()?,
                Err(_) => return Err(OpenError::InternalError),
            }
        };
        let size = loop {
            match file.metadata().map_err(|_| OpenError::InternalError)?.size() as usize {
                0 => wait()?,
                size => break size,
            }
        };
        // The original trusts the file. Reading beyond its end would end the host.
        if size < size_of::<Data<T>>() {
            return Err(OpenError::InternalError);
        }
        let mapping = map(&file, mode.into(), size).ok_or(OpenError::InternalError)?;
        let data = mapping.base_address().cast::<Data<T>>();
        loop {
            // SAFETY: the mapping is large enough, and aligned to a page. Any bytes are a number.
            match unsafe { &(*data).version }.load(Ordering::SeqCst) {
                0 => wait()?,
                version if version == PackageVersion::get().to_u64() => break,
                _ => return Err(OpenError::VersionMismatch),
            }
        }
        Ok(self.storage(&path, mapping, false))
    }

    fn create_file(&mut self) -> Result<Storage<T>, CreateError> {
        let folder = &self.config.path;
        if !Directory::does_exist(folder).map_err(|_| CreateError::RootDirectoryCreationFailure)? {
            match Directory::create(folder, FOLDER) {
                Ok(_) | Err(DirectoryCreateError::DirectoryAlreadyExists) => {}
                Err(_) => return Err(CreateError::RootDirectoryCreationFailure),
            }
        }
        let path = self.config.path_for(&self.name);
        // Removes the file again if anything goes wrong here.
        let mut file = FileBuilder::new(&path)
            .has_ownership(true)
            .creation_mode(CreationMode::CreateExclusive)
            .permission(UNFINISHED)
            .create()
            .map_err(|e| match e {
                FileCreationError::FileAlreadyExists => CreateError::AlreadyExists,
                FileCreationError::InsufficientPermissions => CreateError::InsufficientPermissions,
                _ => CreateError::InternalError,
            })?;
        let size = size_of::<Data<T>>() + self.supplementary_size;
        file.truncate(size).map_err(|_| CreateError::InternalError)?;
        let mut mapping = map(&file, MappingPermission::ReadWrite, size).ok_or(CreateError::InternalError)?;

        let base = mapping.base_address_mut();
        let data = base.cast::<Data<T>>();
        // SAFETY: the mapping has `size` bytes, is aligned to a page, and nobody else can open the file yet. The rest
        // after `Data` belongs to the initializer.
        let is_ready = unsafe {
            addr_of_mut!((*data).version).write(AtomicU64::new(0));
            let rest = NonNull::new_unchecked(base.add(size_of::<Data<T>>()));
            let mut allocator = BumpAllocator::new(rest, self.supplementary_size);
            let initializer = std::mem::replace(&mut self.initializer, Initializer::new(|_, _| false));
            let is_ready = initializer.call(&mut (*data).data, &mut allocator);
            if is_ready {
                (*data).version.store(PackageVersion::get().to_u64(), Ordering::SeqCst);
            }
            is_ready
        };
        if !is_ready {
            return Err(CreateError::InitializationFailed);
        }
        let storage = self.storage(&path, mapping, self.has_ownership);
        file.set_permission(if self.enable_global_access { FOR_EVERYBODY } else { FINISHED }).map_err(|_| {
            // The file does it already.
            storage.release_ownership();
            CreateError::InternalError
        })?;
        file.release_ownership();
        Ok(storage)
    }
}

impl<'builder, T: Shareable> DynamicStorageBuilder<'builder, T, Storage<T>> for Builder<'builder, T> {
    fn has_ownership(mut self, value: bool) -> Self {
        self.has_ownership = value;
        self
    }

    fn enable_global_access(mut self, value: bool) -> Self {
        self.enable_global_access = value;
        self
    }

    fn initializer<F: FnOnce(&mut MaybeUninit<T>, &mut BumpAllocator) -> bool + 'builder>(mut self, value: F) -> Self {
        self.initializer = Initializer::new(value);
        self
    }

    fn timeout(mut self, value: Duration) -> Self {
        self.timeout = value;
        self
    }

    fn supplementary_size(mut self, value: usize) -> Self {
        self.supplementary_size = value;
        self
    }

    fn create(mut self) -> Result<Storage<T>, CreateError> {
        self.create_file()
    }

    fn open(self, mode: AccessMode) -> Result<Storage<T>, OpenError> {
        self.open_file(mode)
    }

    fn open_or_create(mut self) -> Result<Storage<T>, OpenOrCreateError> {
        loop {
            match self.open_file(AccessMode::ReadWrite) {
                Err(OpenError::DoesNotExist) => {}
                other => return Ok(other?),
            }
            match self.create_file() {
                Err(CreateError::AlreadyExists) => {}
                other => return Ok(other?),
            }
        }
    }
}

/// Memory that other processes can map too.
#[derive(Debug)]
pub struct Storage<T: Shareable> {
    path: FilePath,
    mapping: MemoryMapping,
    /// Whether the file goes when this does.
    is_owned: AtomicBool,
    name: FileName,
    data: PhantomData<T>,
}

// SAFETY: it only gives out `&T`, and `T` is `Send` and `Sync`.
unsafe impl<T: Shareable> Send for Storage<T> {}
// SAFETY: as above.
unsafe impl<T: Shareable> Sync for Storage<T> {}

impl<T: Shareable> Abandonable for Storage<T> {
    unsafe fn abandon_in_place(mut this: NonNull<Self>) {
        // SAFETY: the caller does not use it again. The file stays, as after a crash.
        unsafe { std::ptr::drop_in_place(&raw mut this.as_mut().mapping) };
    }
}

impl<T: Shareable> Drop for Storage<T> {
    fn drop(&mut self) {
        if self.has_ownership() {
            let data = self.mapping.base_address_mut().cast::<Data<T>>();
            // SAFETY: only finished memory gets here, and only its owner drops what is in it.
            unsafe { (*data).data.assume_init_drop() };
            // What cannot be removed now is removed when somebody looks for dead synths.
            File::remove(&self.path).ok();
        }
    }
}

impl<T: Shareable> NamedConcept for Storage<T> {
    fn name(&self) -> &FileName {
        &self.name
    }
}

impl<T: Shareable> NamedConceptMgmt for Storage<T> {
    type Configuration = Configuration<T>;

    fn does_exist_cfg(name: &FileName, config: &Configuration<T>) -> Result<bool, NamedConceptDoesExistError> {
        File::does_exist(&config.path_for(name)).map_err(|_| NamedConceptDoesExistError::InternalError)
    }

    fn list_cfg(config: &Configuration<T>) -> Result<Vec<FileName>, NamedConceptListError> {
        let failed = NamedConceptListError::InternalError;
        if !Directory::does_exist(&config.path).map_err(|_| failed)? {
            return Ok(Vec::new());
        }
        let files = Directory::new(&config.path).map_err(|_| failed)?.contents().map_err(|_| failed)?;
        Ok(files.iter().filter_map(|file| config.extract_name_from_file(file.name())).collect())
    }

    unsafe fn remove_cfg(name: &FileName, config: &Configuration<T>) -> Result<bool, NamedConceptRemoveError> {
        File::remove(&config.path_for(name)).map_err(|_| NamedConceptRemoveError::InternalError)
    }

    fn remove_path_hint(value: &Path) -> Result<(), NamedConceptPathHintRemoveError> {
        iceoryx2_cal::dynamic_storage::file::Storage::<()>::remove_path_hint(value)
    }
}

impl<T: Shareable> DynamicStorage<T> for Storage<T> {
    type Builder<'builder> = Builder<'builder, T>;

    fn does_support_persistency() -> bool {
        true
    }

    fn has_ownership(&self) -> bool {
        self.is_owned.load(Ordering::Relaxed)
    }

    fn release_ownership(&self) {
        self.is_owned.store(false, Ordering::Relaxed);
    }

    fn acquire_ownership(&self) {
        self.is_owned.store(true, Ordering::Relaxed);
    }

    fn get(&self) -> &T {
        // SAFETY: both ways to make a `Storage` see to it that the memory is ready.
        unsafe { (*self.mapping.base_address().cast::<Data<T>>()).data.assume_init_ref() }
    }

    unsafe fn get_mut(&self) -> &mut T {
        // SAFETY: as above. The caller sees to it that nobody else uses it.
        unsafe { (*self.mapping.base_address().cast_mut().cast::<Data<T>>()).data.assume_init_mut() }
    }

    unsafe fn __internal_set_type_name_in_config(config: &mut Configuration<T>, type_name: &str) {
        config.type_name = type_name.to_string();
    }
}
