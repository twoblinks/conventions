# sysv-shm

Provides a safe Rust wrapper around the System V shared memory operation
`shmctl(id, IPC_RMID)`. [`sysv-shm-gc`](../sysv-shm-gc/README.md) decides
which segments to remove.

[`remove(id)`](src/lib.rs) marks one segment for removal or returns
the operating system's error. Existing mappings remain valid until the
last process detaches.
