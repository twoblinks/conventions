---
paths:
  - "**/*.nix"
  - "**/*.service"
  - "**/*.timer"
---
# systemd services

Services run with the least privilege that works. Reason: a bug or a
compromised dependency in a root service owns the host.

- No root unless the job needs it (binding a low port, mounting, loading
  kernel modules, writing system configuration). Use `DynamicUser=yes`, or
  `User=` with a dedicated system user when files must keep their owner
  across restarts or other units must name the user.
- Grant the one right a service lacks instead of root:
  - controlling another unit: a polkit rule for
    `org.freedesktop.systemd1.manage-units` that allows only that user,
    those units and those verbs (`restart`, `start`, ...), and a test that
    another unit or verb is refused;
  - a socket or device: group membership (`SupplementaryGroups=`);
  - a capability: `AmbientCapabilities=` with the same
    `CapabilityBoundingSet=`, e.g. `CAP_NET_BIND_SERVICE`.
- Secrets through `LoadCredential=` (readable only by the service), not
  world-readable store paths or environment variables of other units.
- Use systemd's hardening where it does not break the service:
  `ProtectSystem=strict` with `StateDirectory=`/`RuntimeDirectory=` for
  what it writes, `ProtectHome=`, `PrivateTmp=`, `PrivateDevices=`,
  `NoNewPrivileges=`, `ProtectKernel*=`, `ProtectControlGroups=`,
  `RestrictAddressFamilies=`, `RestrictNamespaces=`,
  `SystemCallFilter=@system-service`, `CapabilityBoundingSet=` (empty when
  none is needed), `IPAddressDeny=`/`IPAddressAllow=` for services that
  talk only to known peers. `systemd-analyze security <unit>` shows what
  is left; aim for a low exposure score and note why an option is off.
- A periodic check (health, drift) is a `oneshot` service with a timer.
  It fails loudly (exit code, a message saying what to do) instead of only
  logging, so failure notifications pick it up.
