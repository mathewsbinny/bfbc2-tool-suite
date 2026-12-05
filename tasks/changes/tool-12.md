### Fixed
- dbxedit_parity runs again in the game tier (round TOOL-12). Its 194 differences came from the test's inputs, not from
  graft. The test read DICE's files from the retail install's `Dist\win32` bundles only, so every graft used the
  shipped `levels\MP_005.dbx` (4,681 instances) as its source. DbxEditGUI was recorded on the patched copy in
  `Package\levels\mp_005` (three more instances), so each graft from it copied 3 fewer instances (4,268 against
  4,271; 1,112 against 1,115 into MP_005SR), and every later answer on those files differed. The graft code is
  unchanged since the record and follows DbxEditGUI's rule. The test now takes each recorded file from the level's
  registered bundles (`package.mft`'s level and terrain stacks), choosing the copy with the recorded SHA-1: the
  recording mixes patched and shipped copies.
