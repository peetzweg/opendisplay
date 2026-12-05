# Not a measurement

`20261202-195258-pencil-synthetic-ipad-metalPresentupdatelink.txt` holds no
`updatelink` data. The first `-metalPresent updatelink` build crashed the iPad
app about a second after launch (`EXC_BREAKPOINT`: "UIUpdateLink without
associated phase actions can't request continuous updates"; the crash report
was `OpenSidecariOS-2026-12-02-195257.ips`). The app was then reopened by hand,
without launch arguments, so:
- the one `present timing` line is the `direct` mode;
- there are no probe rows;
- the canvas's single untagged event was a real touch.

The fix (add the action before `requiresContinuousUpdates`) is in
`iOS/MetalVideoRenderer.swift`. The valid `updatelink` run is
`../20261202-195525-pencil-synthetic-ipad-metalPresentupdatelink.txt`.
