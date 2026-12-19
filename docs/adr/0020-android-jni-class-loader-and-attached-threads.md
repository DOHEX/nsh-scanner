# On Android the camera's class comes from the app's loader, and the crate's threads attach to the VM

`src/android.rs` reaches the camera's Java class, `nsh.scanner.ScannerCamera`, through the class loader of the view's
context: the app's loader, which loads the crate's Java library from the package. JNI's `FindClass` would use the
loader of whatever called into Rust, which need not know the class.

The class's native methods (`frame`, `viewChanged`) are registered on the class that loader loaded, again for each
element. Registering them again is harmless, and it is needed right after a development host loaded the class anew.

Threads of the crate's own that hold an element's global references attach to the VM, and drop those references
while attached (`Attached`), as JNI asks: the decoding thread, and the thread that waits for the answer to the
permission's prompt off the UI thread.

## Considered Options

- `FindClass`: it finds the class only when the caller's loader is the app's.
- Registering the natives once per process: a development host that loads the class again would call natives that
  are not registered on the new class.
