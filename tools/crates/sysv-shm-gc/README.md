# sysv-shm-gc

Reclaims System V shared memory on macOS, including segments left by
PostgreSQL in the [Claude Code sandbox](../../../docs/claude-sandbox.md).
It reads `ipcs` and calls [`sysv_shm::remove`](../sysv-shm/README.md)
when no process is attached and both the creator and last user are gone.

`sysv-shm-gc --dry-run` lists candidates for all users. By default the
command removes your own unused segments. As root it removes other
users' segments too, including those intended to outlive their creators.
