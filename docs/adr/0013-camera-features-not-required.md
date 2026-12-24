# The Android library is an AAR whose manifest declares the camera not required

The crate adds the `CAMERA` permission to the apps `nsh` builds. Android's stores read that permission, with no
`<uses-feature>` beside it, as needing `android.hardware.camera` (a back camera) and
`android.hardware.camera.autofocus`, and hide the app from devices without them: some tablets, Chromebooks with only a
front camera, TVs. Yet the scanner works without one: `Scanner.available()` is false and the view reports
`ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, and with `facing` it can scan with a front camera only. An app that only
scans on the side should not lose those devices for it.

So the library declares `android.hardware.camera.any`, `android.hardware.camera` and
`android.hardware.camera.autofocus` with `android:required="false"`. NSH 0.9's crate metadata
(`[package.metadata.nsh.android]`) has no key for features, nor have NSH 0.10's, 0.11's and `nsh.json`, but the manifest of an
Android library (AAR) a crate lists joins the app's, features included. `android/nsh-scanner.jar` becomes
`android/nsh-scanner.aar`: the same classes as its `classes.jar`, and `android/AndroidManifest.xml` (package
`nsh.scanner`, `minSdkVersion` 26). `android/build.sh` builds it at a fixed date, as
[0007](0007-committed-java-jar.md) does the jar, and `--check` compares its manifest and classes. The permission stays
in the metadata, where the README and NSH's docs show it.

Whether the app needs a camera is the product's, not the library's. NSH joins a feature two libraries declare
with the wider `required` (Gradle's rule), so an app that needs one lists its own AAR declaring
`android.hardware.camera.any` required; a library declaring it required could not be overridden the other way.

## Considered Options

- Leaving it to apps: every app would lose the devices first, then learn why from the store.
- A second, manifest-only AAR beside the jar: two files for one library, where an AAR already holds both.
- Asking NSH for a `features` key in the crate metadata: the right shape later, but an AAR does it with NSH 0.9 through
  0.11.
- Declaring only `android.hardware.camera.any`: the stores still imply `android.hardware.camera` from the
  permission; only an explicit `android.hardware.camera` with `required="false"` stops that.

## Consequences

- A change to `android/java` or `android/AndroidManifest.xml` is committed with the AAR `android/build.sh` makes.
- Declaring `android.hardware.camera.flash` is not needed: the permission implies no flash, and `torch` does
  nothing without one.
- The merge is NSH's packaging, not testable here: checked by reading the packaged app's manifest
  (`aapt2 dump xmltree --file AndroidManifest.xml <apk>`).
