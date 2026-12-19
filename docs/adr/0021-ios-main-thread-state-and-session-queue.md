# On iOS the main thread owns an element's state, a serial queue its session

Everything of an element but its frames is the main thread's ([0011](0011-ios-camera.md)): its state, found by its
handle from the callbacks of AVFoundation's queues, which come back to the main queue. A callback that finds the
state already in use (UIKit calling into the element inside one of its own calls) does nothing rather than borrow
it twice. The session is configured, started and stopped on a serial queue of its own, as AVFoundation asks, since
`startRunning` blocks. The frames come on another queue. Sessions and devices are handed between that queue and the
main thread one at a time, as Apple's samples do.

A half turn of the device leaves the view's size as it was, so no layout tells it. The element listens for the
device's orientation notifications, and reads the interface's orientation on the next turn of the main queue, since
the interface turns after the device.

The camera's views under the element are hidden from accessibility: the element is the accessible one, and carries
the app's `accessibilityLabel`.

`AVAuthorizationStatus.restricted` (parental controls, a device policy) is `"denied"`: it is not the user's to change
either, and the system's settings are where it shows.

NSH runs on iOS 15, so the element reads `UIWindowScene.interfaceOrientation` (deprecated for `effectiveGeometry`,
iOS 16) and sets connections' `videoOrientation` (deprecated for `videoRotationAngle`, iOS 17), with
`#[allow(deprecated)]`.

## Consequences

- When NSH's oldest iOS reaches 17, the deprecated calls move to `effectiveGeometry` and `videoRotationAngle`.
