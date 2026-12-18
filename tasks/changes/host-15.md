Round EXIT-CRASH-FIX (HOST-15: the exit crash at 0x006C4802 in bot sessions).

### Changed

- The patch-site table: `lf.vo.sp_af82b0_guard` is applied again, era `all`, verdict keep (a seatbelt in the
  ServerSoldierEntity destructor 0x006C46A0; root cause found by EXIT-CRASH-RE: a bot spawn that faulted in the soldier
  constructor before the human's team join); held out of bfo's vendored module (`pending`) until bfo's exit-crash-fix
  branch is on main.

### Added

- `lf.vo.sp_6c47fc_guard` (0x006C47FC, era `all`, keep): the same destructor's +0x90 list walk on a null list skips
  to its own empty-list exit 0x006C4824; also `pending` until bfo's branch lands.
