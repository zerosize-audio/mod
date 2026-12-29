//! An iceoryx2 service whose memory is ordinary mapped files under the configured root.
//! The stock service needs `/tmp` and `shm_open`, which a macOS sandbox denies.

use std::fmt::Debug;

use iceoryx2::{
    name_generator::default_name_generator::DefaultNameGenerator,
    prelude::ZeroCopySend,
    service::{Service, internal::ServiceInternal},
    unique_id_generator::unique_system_id::UniqueSystemIdGenerator,
};
use iceoryx2_bb_elementary_traits::testing::abandonable::Abandonable;
use iceoryx2_cal::{
    arc_sync_policy::mutex_protected::MutexProtected,
    bag, clock, dynamic_storage, event, hash, monitoring, reactor,
    resizable_shared_memory::dynamic::DynamicMemory,
    serialize, shared_memory,
    shm_allocator::{bump_allocator::BumpAllocator, pool_allocator::PoolAllocator},
    static_storage, trigger, zero_copy_connection,
};

#[derive(Debug, Clone)]
pub struct Files;

impl Service for Files {
    type StaticStorage = static_storage::file::Storage;
    type ConfigSerializer = serialize::recommended::Recommended;
    type PersistentDynamicStorage<T: Debug + Send + Sync + ZeroCopySend + 'static> =
        dynamic_storage::file::Storage<T>;
    type Bag = bag::recommended::Recommended;
    type DynamicStorage<T: Debug + Send + Sync + ZeroCopySend + 'static> =
        dynamic_storage::file::Storage<T>;
    type ServiceNameHasher = hash::recommended::Recommended;
    type SharedMemory = shared_memory::file::Memory<PoolAllocator>;
    type ResizableSharedMemory =
        DynamicMemory<PoolAllocator, shared_memory::file::Memory<PoolAllocator>>;
    type Connection = zero_copy_connection::file::Connection;
    type Event = event::recommended::Ipc;
    type Monitoring = monitoring::file_lock::FileLockMonitoring;
    type Reactor = reactor::recommended::Ipc;
    type LocalTrigger = trigger::recommended::Recommended;
    type ArcThreadSafetyPolicy<T: Send + Debug + Abandonable> = MutexProtected<T>;
    type BlackboardMgmt<K: Send + Sync + Debug + ZeroCopySend + 'static> =
        dynamic_storage::file::Storage<K>;
    type BlackboardPayload = shared_memory::file::Memory<BumpAllocator>;
    type UniqueId = UniqueSystemIdGenerator<Self>;
    type NameGenerator = DefaultNameGenerator;
    type Clock = clock::posix::PosixClock<Self::Event>;
}

impl ServiceInternal<Self> for Files {}
