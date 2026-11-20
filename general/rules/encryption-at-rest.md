# Encryption at rest

Encrypt all stored data at rest (disks, volumes, databases, backups,
snapshots, buckets): they outlive their machines and pass through the
provider's hands. Turn it on at creation (often impossible later), in the
declarative config, not a console. Provider-managed keys are the minimum;
where practical add a layer whose keys the provider never sees (client-side
encrypted backups and state files, LUKS), weighing how a disk is unlocked
after a reboot.
