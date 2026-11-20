# Remote hosts

Run long or state-changing operations on a remote host (migrations,
repartitioning, large copies, upgrades by hand) inside `tmux` on that host,
not directly in the SSH session. Reason: a dropped connection must not kill
the operation halfway. Hosts you manage should have `tmux` installed.
