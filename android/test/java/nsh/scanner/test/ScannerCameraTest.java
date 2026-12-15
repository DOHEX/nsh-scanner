package nsh.scanner.test;

import android.app.Activity;
import android.app.Instrumentation;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.graphics.RectF;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.os.HandlerThread;
import android.os.SystemClock;
import android.util.Size;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.function.BooleanSupplier;
import nsh.scanner.ScannerCamera;

/**
 * {@link ScannerCamera} on a device: its choices (the turn of frames, the sizes, the focus, the errors' codes), how
 * its preview and the frame held cover the view, the frame held through pauses, and the camera itself, which opens,
 * tells it is ready, hands Rust frames as Rust reads them, stops them while paused, and closes. The last needs a back
 * camera, which an emulator has with {@code -camera-back emulated}.
 *
 * <p>Each public method is a test ({@link Runner}). They run on the instrumentation's thread, and do on the UI thread
 * what the element does there.
 */
public final class ScannerCameraTest {
    /** The view's size in pixels: a portrait viewfinder narrower than the frames. */
    private static final int WIDTH = 300;
    private static final int HEIGHT = 600;
    /** What an emulator's camera may take to open, or to start a preview. */
    private static final long CAMERA_TIMEOUT = 30_000;
    private static final long UI_TIMEOUT = 5_000;

    private final Instrumentation instrumentation;
    private final Activity activity;
    /** The events the camera told its element, as {@code name json}. */
    private final List<String> events = Collections.synchronizedList(new ArrayList<>());
    private ScannerCamera camera;
    private boolean destroyed;

    ScannerCameraTest(Instrumentation instrumentation, Activity activity) {
        this.instrumentation = instrumentation;
        this.activity = activity;
        onMain(() -> camera = new ScannerCamera(activity, (name, json) -> events.add(name + " " + json), 1));
    }

    /** Destroys the camera, as its element does, and takes its view away. */
    void tearDown() {
        onMain(() -> {
            if (!destroyed) camera.destroy();
            activity.setContentView(new View(activity));
        });
    }

    // --- Choices ------------------------------------------------------------------------------------------------

    public void framesTurnByTheSensorLessTheDisplay() {
        // Sensor, display, the turn that stands a frame upright on the display.
        int[][] cases = {
            {90, 0, 90}, {90, 90, 0}, {90, 180, 270}, {90, 270, 180},
            {270, 0, 270}, {270, 90, 180}, {270, 180, 90}, {270, 270, 0},
            {0, 0, 0}, {0, 90, 270}, {180, 0, 180}, {180, 270, 270},
        };
        for (int[] c : cases) {
            Peek.set(camera, "sensorOrientation", c[0]);
            Peek.set(camera, "displayRotation", c[1]);
            equal(c[2], Peek.call(camera, "rotation"), "the turn of a sensor at " + c[0] + "° on a display at " + c[1] + "°");
        }
    }

    public void focusIsContinuousWhenTheCameraCanBe() {
        int picture = CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE;
        int video = CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO;
        int auto = CaptureRequest.CONTROL_AF_MODE_AUTO;
        int macro = CaptureRequest.CONTROL_AF_MODE_MACRO;
        int off = CaptureRequest.CONTROL_AF_MODE_OFF;
        equal(picture, focus(new int[] {auto, video, picture, off}), "focus with every mode");
        equal(video, focus(new int[] {off, auto, video}), "focus without continuous picture");
        equal(auto, focus(new int[] {macro, auto}), "focus with auto and macro");
        equal(off, focus(new int[] {macro}), "focus with macro only");
        equal(off, focus(new int[] {}), "focus with no mode");
        equal(off, focus(null), "focus the camera does not report");
    }

    public void cameraErrorsHaveTheElementsCodes() {
        equal("EBUSY", Peek.call(ScannerCamera.class, "deviceErrorCode", CameraDevice.StateCallback.ERROR_CAMERA_IN_USE), "camera in use");
        equal("EBUSY", Peek.call(ScannerCamera.class, "deviceErrorCode", CameraDevice.StateCallback.ERROR_MAX_CAMERAS_IN_USE), "too many cameras");
        equal("EACCES", Peek.call(ScannerCamera.class, "deviceErrorCode", CameraDevice.StateCallback.ERROR_CAMERA_DISABLED), "camera disabled");
        equal("EIO", Peek.call(ScannerCamera.class, "deviceErrorCode", CameraDevice.StateCallback.ERROR_CAMERA_DEVICE), "device error");
        equal("EIO", Peek.call(ScannerCamera.class, "deviceErrorCode", CameraDevice.StateCallback.ERROR_CAMERA_SERVICE), "service error");

        equal("EBUSY", Peek.call(ScannerCamera.class, "accessErrorCode", CameraAccessException.CAMERA_IN_USE), "access: in use");
        equal("EBUSY", Peek.call(ScannerCamera.class, "accessErrorCode", CameraAccessException.MAX_CAMERAS_IN_USE), "access: too many");
        equal("EBUSY", Peek.call(ScannerCamera.class, "accessErrorCode", CameraAccessException.CAMERA_DISCONNECTED), "access: disconnected");
        equal("EACCES", Peek.call(ScannerCamera.class, "accessErrorCode", CameraAccessException.CAMERA_DISABLED), "access: disabled");
        equal("EIO", Peek.call(ScannerCamera.class, "accessErrorCode", CameraAccessException.CAMERA_ERROR), "access: error");
    }

    public void previewsAreTheLargestOfTheFramesRatio() {
        Size[] previews = {
            new Size(3840, 2160), new Size(1920, 1080), new Size(1280, 720), new Size(1440, 1080),
            new Size(640, 480), new Size(1080, 1920), new Size(1088, 1088),
        };
        equal(new Size(1920, 1080), largest(previews, new Size(1280, 720)), "the largest 16:9 within 1920");
        equal(new Size(1440, 1080), largest(previews, new Size(640, 480)), "the largest 4:3");
        equal(new Size(1080, 1920), largest(previews, new Size(720, 1280)), "a portrait ratio is its own");
        equal(new Size(1088, 1088), largest(previews, new Size(480, 480)), "square");
        equal(null, largest(previews, new Size(1000, 600)), "a ratio no preview has");
        equal(null, largest(new Size[] {new Size(4000, 3000)}, new Size(640, 480)), "only previews too large");
    }

    // --- The view -----------------------------------------------------------------------------------------------

    /**
     * For each turn of the sensor and the display: the preview covers the view, centered, upright on the display;
     * the frame held covers it the same, each point of the scene where the preview shows it; and Rust is told the
     * turn and the view's size in dp.
     */
    public void thePreviewAndTheFrameHeldCoverTheViewAlike() {
        attach();
        onMain(() -> camera.setPaused(true, 1));
        showHeld(1, 1280, 720);
        waitFor("the frame held to show", UI_TIMEOUT, () -> still().getVisibility() == View.VISIBLE && still().getWidth() == WIDTH);
        float density = activity.getResources().getDisplayMetrics().density;
        int[][] cases = {{90, 0}, {90, 90}, {90, 180}, {90, 270}, {270, 0}, {270, 90}, {270, 270}, {0, 0}, {0, 90}, {180, 90}};
        for (int[] c : cases) {
            int sensor = c[0];
            int display = c[1];
            String name = "a sensor at " + sensor + "° on a display at " + display + "°: ";
            Matrix[] matrices = new Matrix[2];
            onMain(() -> {
                Peek.set(camera, "previewSize", new Size(1280, 720));
                Peek.set(camera, "sensorOrientation", sensor);
                Peek.set(camera, "displayRotation", display);
                Peek.call(camera, "transform");
                matrices[0] = texture().getTransform(null);
                matrices[1] = new Matrix(still().getImageMatrix());
            });

            // The texture stretches the camera's buffer, upright in the device's natural orientation, over the view.
            RectF preview = mapped(matrices[0], WIDTH, HEIGHT);
            RectF held = mapped(matrices[1], 1280, 720);
            boolean naturallyPortrait = sensor % 180 != 0;
            boolean turned = display % 180 != 0;
            float aspect = naturallyPortrait != turned ? 720f / 1280f : 1280f / 720f;
            covers(preview, aspect, name + "the preview");
            covers(held, aspect, name + "the frame held");
            near(preview.left, held.left, 1, name + "left of the frame held");
            near(preview.top, held.top, 1, name + "top of the frame held");
            near(preview.right, held.right, 1, name + "right of the frame held");
            near(preview.bottom, held.bottom, 1, name + "bottom of the frame held");

            // The top of the device's natural orientation: on the display, where its top went.
            float[] top = map(matrices[0], WIDTH / 2f, 0);
            float[] expected;
            switch (display) {
                case 90:
                    expected = new float[] {preview.left, HEIGHT / 2f};
                    break;
                case 180:
                    expected = new float[] {WIDTH / 2f, preview.bottom};
                    break;
                case 270:
                    expected = new float[] {preview.right, HEIGHT / 2f};
                    break;
                default:
                    expected = new float[] {WIDTH / 2f, preview.top};
            }
            near(expected[0], top[0], 1, name + "x of the natural top");
            near(expected[1], top[1], 1, name + "y of the natural top");
            // The same point of the frame as stored: the edge that the sensor's turn makes its top.
            float[] stored;
            switch (sensor) {
                case 90:
                    stored = map(matrices[1], 0, 360);
                    break;
                case 180:
                    stored = map(matrices[1], 640, 720);
                    break;
                case 270:
                    stored = map(matrices[1], 1280, 360);
                    break;
                default:
                    stored = map(matrices[1], 640, 0);
            }
            near(top[0], stored[0], 1, name + "x of the natural top in the frame held");
            near(top[1], stored[1], 1, name + "y of the natural top in the frame held");

            Natives.ViewChange told = Natives.viewChange();
            equal((sensor - display + 360) % 360, told.rotation, name + "the turn Rust is told");
            near(WIDTH / density, told.viewWidth, 0.01f, name + "the view's width Rust is told, in dp");
            near(HEIGHT / density, told.viewHeight, 0.01f, name + "the view's height Rust is told, in dp");
        }
    }

    public void aFrameHeldShowsOnlyWhileItsPauseLasts() {
        attach();
        onMain(() -> camera.setPaused(true, 8));
        showHeld(7, 64, 48);
        equal(View.GONE, still().getVisibility(), "the frame of an earlier pause");
        showHeld(8, 64, 48);
        equal(View.VISIBLE, still().getVisibility(), "the frame of the pause");
        // Going on with the camera closed: no preview's frame will come to hide it.
        onMain(() -> camera.setPaused(false, 8));
        equal(View.GONE, still().getVisibility(), "the frame held once the pause ended");
        showHeld(8, 64, 48);
        equal(View.GONE, still().getVisibility(), "a frame of the pause that ended");
    }

    public void destroyingEndsTheCamerasThread() {
        attach();
        HandlerThread thread = (HandlerThread) Peek.get(camera, "thread");
        check(thread.isAlive(), "the camera's thread runs");
        onMain(() -> camera.destroy());
        destroyed = true;
        waitFor("the camera's thread to end", UI_TIMEOUT, () -> !thread.isAlive());
        onMain(() -> camera.setRunning(true));
        instrumentation.waitForIdleSync();
        equal(false, Peek.get(camera, "open"), "a camera run once destroyed opens");
    }

    // --- The camera ---------------------------------------------------------------------------------------------

    /** The frames' and preview's sizes the camera's own sizes give: one ratio, the closest to the view's. */
    public void framesAndPreviewsShareTheRatioClosestToTheView() throws CameraAccessException {
        StreamConfigurationMap map = backCameraMap();
        List<Size> frames = Arrays.asList(map.getOutputSizes(ImageFormat.YUV_420_888));
        List<Size> previews = Arrays.asList(map.getOutputSizes(SurfaceTexture.class));
        float[][] views = {{300, 600}, {600, 300}, {411, 411}, {0, 0}};
        for (float[] view : views) {
            String name = "a view " + view[0] + " × " + view[1] + " dp (frames " + frames + ", previews " + previews + "): ";
            Size[] chosen = (Size[]) Peek.call(ScannerCamera.class, "sizes", map, view[0], view[1]);
            Size frame = chosen[0];
            Size preview = chosen[1];
            check(frames.contains(frame), name + frame + " is a frame size");
            check(previews.contains(preview), name + preview + " is a preview size");
            check(Math.max(frame.getWidth(), frame.getHeight()) <= 1280, name + frame + " is 1280 or less");
            check(Math.max(preview.getWidth(), preview.getHeight()) <= 1920, name + preview + " is 1920 or less");
            equal(
                    (long) frame.getWidth() * preview.getHeight(),
                    (long) frame.getHeight() * preview.getWidth(),
                    name + frame + " and " + preview + " are of one ratio");
            float wanted = view[0] > 0 ? ratio(view[0], view[1]) : 16f / 9f;
            float best = Float.MAX_VALUE;
            for (Size size : frames) {
                if (Math.max(size.getWidth(), size.getHeight()) > 1280 || largest(map.getOutputSizes(SurfaceTexture.class), size) == null) continue;
                best = Math.min(best, Math.abs(ratio(size.getWidth(), size.getHeight()) - wanted));
            }
            float off = Math.abs(ratio(frame.getWidth(), frame.getHeight()) - wanted);
            check(off <= best + 0.01f, name + frame + " is " + off + " from the view's ratio, the closest " + best);
        }
    }

    /**
     * The camera opens and tells its element it is ready; Rust gets frames of the size chosen, its planes direct
     * and long enough for their strides, with the turn and the view's size; a pause stops them, its frame showing
     * until the preview's next; a stop stops them; and the camera opens again.
     */
    public void theCameraRunsPausesStopsAndRunsAgain() throws CameraAccessException {
        StreamConfigurationMap map = backCameraMap();
        attach();
        Natives.reset();
        onMain(() -> camera.setRunning(true));
        waitFor("the camera to tell it is ready", CAMERA_TIMEOUT, () -> told("ready") == 1);
        waitFor("a frame to reach Rust", CAMERA_TIMEOUT, () -> Natives.frame().count > 0);

        Natives.Frame frame = Natives.frame();
        float density = activity.getResources().getDisplayMetrics().density;
        Size[] sizes = (Size[]) Peek.call(ScannerCamera.class, "sizes", map, WIDTH / density, HEIGHT / density);
        equal(sizes[0], new Size(frame.width, frame.height), "the frame's size, " + frame);
        check(frame.rowStride >= frame.width, "rows at least a frame wide, " + frame);
        check(frame.lumaCapacity >= (long) (frame.height - 1) * frame.rowStride + frame.width, "the luminance plane holds its rows, " + frame);
        check(frame.chromaPixelStride == 1 || frame.chromaPixelStride == 2, "chroma samples 1 or 2 bytes apart, " + frame);
        int columns = (frame.width + 1) / 2;
        int rows = (frame.height + 1) / 2;
        long chroma = (long) (rows - 1) * frame.chromaRowStride + (long) (columns - 1) * frame.chromaPixelStride + 1;
        check(frame.uCapacity >= chroma, "the U plane holds its samples, " + frame);
        check(frame.vCapacity >= chroma, "the V plane holds its samples, " + frame);
        equal(Peek.call(camera, "rotation"), frame.rotation, "the frame's turn, " + frame);
        near(WIDTH / density, frame.viewWidth, 0.01f, "the view's width with the frame, " + frame);
        near(HEIGHT / density, frame.viewHeight, 0.01f, "the view's height with the frame, " + frame);
        equal(frame.rotation, Natives.viewChange().rotation, "the turn the view told");

        onMain(() -> camera.setPaused(true, 1));
        long paused = framesSettled("paused");
        showHeld(1, frame.width, frame.height);
        equal(View.VISIBLE, still().getVisibility(), "the frame held while paused");
        onMain(() -> camera.setPaused(false, 1));
        waitFor("the preview's next frame to hide the frame held", CAMERA_TIMEOUT, () -> still().getVisibility() == View.GONE);
        waitFor("frames once going on", CAMERA_TIMEOUT, () -> Natives.frame().count > paused);

        onMain(() -> camera.setRunning(false));
        long stopped = framesSettled("stopped");
        onMain(() -> camera.setRunning(true));
        waitFor("the camera to tell it is ready again", CAMERA_TIMEOUT, () -> told("ready") == 2);
        waitFor("frames once running again", CAMERA_TIMEOUT, () -> Natives.frame().count > stopped);
        equal(0, told("error"), "errors told, of " + events);
    }

    // --- Helpers --------------------------------------------------------------------------------------------------

    /** Shows the camera's view in the activity, {@link #WIDTH} × {@link #HEIGHT}, and waits for its surface. */
    private void attach() {
        onMain(() -> activity.setContentView(camera.view(), new ViewGroup.LayoutParams(WIDTH, HEIGHT)));
        waitFor("the preview's surface", UI_TIMEOUT, () -> texture().isAvailable() && texture().getWidth() == WIDTH);
        instrumentation.waitForIdleSync();
    }

    private TextureView texture() {
        return (TextureView) ((FrameLayout) camera.view()).getChildAt(0);
    }

    private ImageView still() {
        return (ImageView) ((FrameLayout) camera.view()).getChildAt(1);
    }

    /** Hands the camera a frame of pause {@code pause} to show, as Rust's decoding thread does. */
    private void showHeld(long pause, int width, int height) {
        camera.showHeld(pause, ByteBuffer.allocateDirect(width * height * 4), width, height);
        instrumentation.waitForIdleSync();
    }

    /** How many frames reached Rust once they stopped coming, the camera being {@code what}. */
    private long framesSettled(String what) {
        SystemClock.sleep(1000);
        long settled = Natives.frame().count;
        SystemClock.sleep(1500);
        equal(settled, Natives.frame().count, "frames reaching Rust while " + what);
        return settled;
    }

    private int told(String event) {
        int count = 0;
        synchronized (events) {
            for (String told : events) if (told.startsWith(event + " ")) count++;
        }
        return count;
    }

    private StreamConfigurationMap backCameraMap() throws CameraAccessException {
        CameraManager manager = activity.getSystemService(CameraManager.class);
        String id = (String) Peek.call(ScannerCamera.class, "backCamera", manager);
        check(id != null, "a back camera (an emulator needs -camera-back emulated)");
        StreamConfigurationMap map = manager.getCameraCharacteristics(id).get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
        check(map != null, "the back camera's sizes");
        return map;
    }

    private static Object focus(int[] available) {
        return Peek.call(ScannerCamera.class, "focusMode", (Object) available);
    }

    private static Size largest(Size[] sizes, Size of) {
        return (Size) Peek.call(ScannerCamera.class, "largestOfRatio", sizes, of);
    }

    private static float ratio(float width, float height) {
        return Math.max(width, height) / Math.min(width, height);
    }

    private static RectF mapped(Matrix matrix, float width, float height) {
        RectF rect = new RectF(0, 0, width, height);
        matrix.mapRect(rect);
        return rect;
    }

    private static float[] map(Matrix matrix, float x, float y) {
        float[] point = {x, y};
        matrix.mapPoints(point);
        return point;
    }

    /** {@code rect} covers the view, centered, as large as that takes, {@code aspect} wide for each high. */
    private static void covers(RectF rect, float aspect, String what) {
        String shown = what + " at " + rect;
        check(rect.left <= 0.5f && rect.top <= 0.5f && rect.right >= WIDTH - 0.5f && rect.bottom >= HEIGHT - 0.5f, shown + " covers the view");
        near(WIDTH / 2f, rect.centerX(), 0.5f, shown + ", centered across");
        near(HEIGHT / 2f, rect.centerY(), 0.5f, shown + ", centered down");
        check(Math.abs(rect.width() - WIDTH) < 1 || Math.abs(rect.height() - HEIGHT) < 1, shown + " fills the view on one side");
        near(aspect, rect.width() / rect.height(), 0.01f, shown + ", its aspect");
    }

    private void onMain(Runnable runnable) {
        Throwable[] thrown = new Throwable[1];
        instrumentation.runOnMainSync(() -> {
            try {
                runnable.run();
            } catch (Throwable e) {
                thrown[0] = e;
            }
        });
        if (thrown[0] instanceof RuntimeException) throw (RuntimeException) thrown[0];
        if (thrown[0] instanceof Error) throw (Error) thrown[0];
    }

    private static void waitFor(String what, long millis, BooleanSupplier done) {
        long end = SystemClock.uptimeMillis() + millis;
        while (!done.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) throw new AssertionError("timed out after " + millis + " ms waiting for " + what);
            SystemClock.sleep(20);
        }
    }

    private static void check(boolean holds, String what) {
        if (!holds) throw new AssertionError(what);
    }

    private static void equal(Object expected, Object actual, String what) {
        boolean same = expected == null ? actual == null : expected.equals(actual);
        if (!same) throw new AssertionError(what + ": expected " + expected + ", got " + actual);
    }

    private static void equal(long expected, long actual, String what) {
        if (expected != actual) throw new AssertionError(what + ": expected " + expected + ", got " + actual);
    }

    private static void near(float expected, float actual, float within, String what) {
        if (!(Math.abs(expected - actual) <= within)) throw new AssertionError(what + ": expected " + expected + " ± " + within + ", got " + actual);
    }
}
