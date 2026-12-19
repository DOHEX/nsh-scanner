# The Java classes are a committed, reproducible jar

The jar is now the `classes.jar` of a committed AAR, which also carries a manifest: [0013](0013-camera-features-not-required.md).

NSH packages Java libraries as jar, dex or AAR files listed in `[package.metadata.nsh.android]`, never as sources,
and an app installs the crate as it is published, with no build step for Java. So `android/nsh-scanner.jar` is
committed beside its sources, built by `android/build.sh`, and CI rebuilds it and fails when its classes differ.

A jar is the same bytes for the same sources only with the same compiler and platform, so the script pins both: the
JDK's major version (`android/.java-version`, which CI's `setup-java` reads too) and the API 35 platform it compiles
against. It also checks that the native methods the classes declare are those `src/android.rs` registers, which
otherwise only fails on a device. The classes are Java 11 bytecode, as nsh compiles its own Java, and the package's
d8 desugars it.

## Considered Options

- Gradle: NSH does not build with it, and it would be a second build system for one class.
- Compiling the Java in `build.rs`: every app build would need a JDK, and the metadata lists files beside
  `Cargo.toml`, not in Cargo's output directory.
- Compiling against the API 26 platform, which would reject any API newer than the oldest Android NSH runs on:
  left for later; the classes guard no API by version, so for now that holds by review.
