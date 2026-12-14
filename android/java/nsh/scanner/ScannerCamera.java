package nsh.scanner;

import android.Manifest;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.hardware.display.DisplayManager;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.util.Log;
import android.util.Size;
import android.view.Display;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.function.BiConsumer;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * The camera of one scanner view, made for its element by the crate's Rust ({@code src/android.rs}): the back
 * camera's preview, through Camera2, in a {@link TextureView} it fills as a viewfinder does (scaled to cover the
 * view, cut at the sides it overflows), and the luminance plane of each frame handed to Rust ({@link #frame}) with
 * the turn that stands it upright on the display and the view's size.
 *
 * <p>The UI thread runs the view's callbacks and decides whether the camera is open ({@link #update}): while the
 * element runs it, the view shows, and the app may use the camera. The camera's own thread opens and closes it and
 * receives its frames; a camera that opens for a decision taken back since is closed at once. An error closes the
 * camera, tells the element, and keeps it closed until the element runs it again.
 */
public final class ScannerCamera
        implements TextureView.SurfaceTextureListener, DisplayManager.DisplayListener, View.OnAttachStateChangeListener {
    private static final String TAG = "nsh-scanner";
    /** The longest side of the frames read: codes a sixth of the view wide still read, and fast. */
    private static final int MAX_FRAME = 1280;
    /** The longest side of the preview. */
    private static final int MAX_PREVIEW = 1920;

    /**
     * Hands Rust the luminance plane of a frame, {@code width} × {@code height} pixels in rows {@code rowStride}
     * bytes apart, which must turn {@code rotation} degrees clockwise to stand upright on the display, shown in a
     * view {@code viewWidth} × {@code viewHeight} dp large. Registered by {@code src/android.rs}; Rust is done with
     * the buffer when it returns.
     */
    static native void frame(
            long handle,
            ByteBuffer luma,
            int width,
            int height,
            int rowStride,
            int rotation,
            float viewWidth,
            float viewHeight);

    private final Context context;
    private final BiConsumer<String, String> listener;
    private final long handle;
    private final TextureView view;
    private final float density;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final HandlerThread thread = new HandlerThread("nsh-scanner-camera");
    private final Handler cameraThread;

    // The UI thread's.
    private boolean running;
    /** An error closed the camera: it stays closed until the element runs it again. */
    private boolean failed;
    private boolean destroyed;
    private SurfaceTexture texture;
    /** Whether the camera's thread was last told to open the camera. */
    private boolean open;

    // The camera thread's.
    private CameraDevice device;
    private ImageReader reader;
    private Surface previewSurface;
    /** Changes with each open and close: callbacks of an earlier one close what they get. */
    private int opening;
    private boolean linkFailureLogged;

    // Written on one thread, read on the other.
    /** The display's rotation from its natural orientation, counterclockwise, in degrees. */
    private volatile int displayRotation;
    /** How far the sensor's frames turn clockwise to stand upright in the device's natural orientation. */
    private volatile int sensorOrientation = 90;
    private volatile Size previewSize;
    private volatile float viewWidth;
    private volatile float viewHeight;

    public ScannerCamera(Context context, BiConsumer<String, String> listener, long handle) {
        this.context = context;
        this.listener = listener;
        this.handle = handle;
        density = context.getResources().getDisplayMetrics().density;
        view = new TextureView(context);
        // The element is the accessible one: it carries the app's label.
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        view.setSurfaceTextureListener(this);
        view.addOnAttachStateChangeListener(this);
        thread.start();
        cameraThread = new Handler(thread.getLooper());
    }

    /** The view that fills the element. */
    public View view() {
        return view;
    }

    /** The element runs the camera, or stops it. UI thread. */
    public void setRunning(boolean on) {
        if (on && !running) failed = false;
        running = on;
        update();
    }

    /** The user answered the camera's permission prompt. Any thread. */
    public void permissionAnswered() {
        main.post(this::update);
    }

    /** The element is gone: the camera closes and its thread ends. UI thread. */
    public void destroy() {
        destroyed = true;
        update();
        view.removeOnAttachStateChangeListener(this);
        displays().unregisterDisplayListener(this);
        cameraThread.post(thread::quitSafely);
    }

    /** Opens or closes the camera as the element, the view and the permission now say. UI thread. */
    private void update() {
        boolean wanted = running && !failed && !destroyed && texture != null && granted();
        if (wanted == open) return;
        open = wanted;
        if (wanted) {
            SurfaceTexture target = texture;
            cameraThread.post(() -> openCamera(target));
        } else {
            cameraThread.post(this::closeCamera);
        }
    }

    private boolean granted() {
        return context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED;
    }

    // --- The view ---------------------------------------------------------------------------------------------

    @Override
    public void onSurfaceTextureAvailable(SurfaceTexture surface, int width, int height) {
        texture = surface;
        resized(width, height);
        update();
    }

    @Override
    public void onSurfaceTextureSizeChanged(SurfaceTexture surface, int width, int height) {
        resized(width, height);
    }

    @Override
    public boolean onSurfaceTextureDestroyed(SurfaceTexture surface) {
        texture = null;
        update();
        // Released after the camera stopped drawing into it, on the camera's thread; at once when that thread
        // ended with the element.
        if (!cameraThread.post(surface::release)) surface.release();
        return false;
    }

    @Override
    public void onSurfaceTextureUpdated(SurfaceTexture surface) {}

    @Override
    public void onViewAttachedToWindow(View v) {
        displays().registerDisplayListener(this, main);
        rotated();
    }

    @Override
    public void onViewDetachedFromWindow(View v) {
        displays().unregisterDisplayListener(this);
    }

    /** A display turned: a half turn changes no size, so only this tells. */
    @Override
    public void onDisplayChanged(int displayId) {
        rotated();
    }

    @Override
    public void onDisplayAdded(int displayId) {}

    @Override
    public void onDisplayRemoved(int displayId) {}

    private DisplayManager displays() {
        return (DisplayManager) context.getSystemService(Context.DISPLAY_SERVICE);
    }

    private void resized(int width, int height) {
        viewWidth = width / density;
        viewHeight = height / density;
        rotated();
    }

    private void rotated() {
        Display display = view.getDisplay();
        if (display != null) displayRotation = degrees(display.getRotation());
        transform();
    }

    private static int degrees(int surfaceRotation) {
        switch (surfaceRotation) {
            case Surface.ROTATION_90:
                return 90;
            case Surface.ROTATION_180:
                return 180;
            case Surface.ROTATION_270:
                return 270;
            default:
                return 0;
        }
    }

    /**
     * Fills the view with the preview, upright on the display. The view shows the camera's buffer upright in the
     * device's natural orientation, stretched over the view; this undoes the stretch, turns the picture back by the
     * display's rotation and scales it to cover the view, centered. UI thread.
     */
    private void transform() {
        Size preview = previewSize;
        float width = view.getWidth();
        float height = view.getHeight();
        if (preview == null || width == 0 || height == 0) return;
        boolean sideways = sensorOrientation % 180 != 0;
        float naturalWidth = sideways ? preview.getHeight() : preview.getWidth();
        float naturalHeight = sideways ? preview.getWidth() : preview.getHeight();
        int rotation = displayRotation;
        boolean turned = rotation % 180 != 0;
        float shownWidth = turned ? naturalHeight : naturalWidth;
        float shownHeight = turned ? naturalWidth : naturalHeight;
        float scale = Math.max(width / shownWidth, height / shownHeight);
        Matrix matrix = new Matrix();
        matrix.setScale(naturalWidth / width, naturalHeight / height);
        matrix.postTranslate(-naturalWidth / 2f, -naturalHeight / 2f);
        matrix.postRotate(-rotation);
        matrix.postScale(scale, scale);
        matrix.postTranslate(width / 2f, height / 2f);
        view.setTransform(matrix);
    }

    // --- The camera (its thread) ------------------------------------------------------------------------------

    private void openCamera(SurfaceTexture target) {
        closeCamera();
        int token = opening;
        CameraManager manager = (CameraManager) context.getSystemService(Context.CAMERA_SERVICE);
        try {
            String id = backCamera(manager);
            if (id == null) {
                fail("ERR_FEATURE_UNAVAILABLE_ON_PLATFORM", "this device has no back camera");
                return;
            }
            CameraCharacteristics characteristics = manager.getCameraCharacteristics(id);
            Integer orientation = characteristics.get(CameraCharacteristics.SENSOR_ORIENTATION);
            sensorOrientation = orientation == null ? 90 : orientation;
            StreamConfigurationMap map = characteristics.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            if (map == null) {
                fail("EIO", "the camera reports no stream sizes");
                return;
            }
            Size[] sizes = sizes(map, viewWidth, viewHeight);
            previewSize = sizes[1];
            main.post(this::transform);
            target.setDefaultBufferSize(sizes[1].getWidth(), sizes[1].getHeight());
            previewSurface = new Surface(target);
            reader = ImageReader.newInstance(sizes[0].getWidth(), sizes[0].getHeight(), ImageFormat.YUV_420_888, 2);
            reader.setOnImageAvailableListener(this::onFrame, cameraThread);
            int focus = focusMode(characteristics.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES));
            manager.openCamera(
                    id,
                    new CameraDevice.StateCallback() {
                        @Override
                        public void onOpened(CameraDevice camera) {
                            if (token != opening) {
                                camera.close();
                                return;
                            }
                            device = camera;
                            startPreview(token, focus);
                        }

                        @Override
                        public void onDisconnected(CameraDevice camera) {
                            camera.close();
                            if (token == opening) fail("EBUSY", "another app took the camera");
                        }

                        @Override
                        public void onError(CameraDevice camera, int error) {
                            camera.close();
                            if (token == opening) fail(deviceErrorCode(error), "the camera failed (error " + error + ")");
                        }
                    },
                    cameraThread);
        } catch (CameraAccessException e) {
            fail(accessErrorCode(e.getReason()), String.valueOf(e.getMessage()));
        } catch (SecurityException e) {
            fail("EACCES", "the app may not use the camera");
        } catch (RuntimeException e) {
            fail("EIO", String.valueOf(e));
        }
    }

    @SuppressWarnings("deprecation") // The list form is the one API 26 has.
    private void startPreview(int token, int focus) {
        try {
            device.createCaptureSession(
                    Arrays.asList(previewSurface, reader.getSurface()),
                    new CameraCaptureSession.StateCallback() {
                        @Override
                        public void onConfigured(CameraCaptureSession session) {
                            if (token != opening) {
                                session.close();
                                return;
                            }
                            try {
                                CaptureRequest.Builder request =
                                        device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                                request.addTarget(previewSurface);
                                request.addTarget(reader.getSurface());
                                request.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO);
                                request.set(CaptureRequest.CONTROL_AF_MODE, focus);
                                session.setRepeatingRequest(request.build(), null, cameraThread);
                            } catch (CameraAccessException e) {
                                fail(accessErrorCode(e.getReason()), String.valueOf(e.getMessage()));
                            } catch (RuntimeException e) {
                                fail("EIO", String.valueOf(e));
                            }
                        }

                        @Override
                        public void onConfigureFailed(CameraCaptureSession session) {
                            if (token == opening) fail("EIO", "the camera refused the preview's configuration");
                        }
                    },
                    cameraThread);
        } catch (CameraAccessException e) {
            fail(accessErrorCode(e.getReason()), String.valueOf(e.getMessage()));
        } catch (RuntimeException e) {
            fail("EIO", String.valueOf(e));
        }
    }

    /** Closes what is open; callbacks of the camera being opened close it when they come. */
    private void closeCamera() {
        opening++;
        if (device != null) {
            device.close();
            device = null;
        }
        if (reader != null) {
            reader.close();
            reader = null;
        }
        if (previewSurface != null) {
            previewSurface.release();
            previewSurface = null;
        }
    }

    /** Closes the camera and tells the element why; it stays closed until the element runs it again. */
    private void fail(String code, String message) {
        Log.w(TAG, "camera " + code + ": " + message);
        closeCamera();
        main.post(() -> {
            failed = true;
            open = false;
        });
        try {
            JSONObject error = new JSONObject();
            error.put("code", code);
            error.put("message", message);
            listener.accept("error", error.toString());
        } catch (JSONException e) {
            Log.e(TAG, "error not told", e);
        }
    }

    private void onFrame(ImageReader frames) {
        Image image = frames.acquireLatestImage();
        if (image == null) return;
        try {
            Image.Plane luma = image.getPlanes()[0];
            int rotation = (sensorOrientation - displayRotation + 360) % 360;
            frame(
                    handle,
                    luma.getBuffer(),
                    image.getWidth(),
                    image.getHeight(),
                    luma.getRowStride(),
                    rotation,
                    viewWidth,
                    viewHeight);
        } catch (LinkageError e) {
            if (!linkFailureLogged) {
                linkFailureLogged = true;
                Log.e(TAG, "frames are not read: the native method is not registered", e);
            }
        } finally {
            image.close();
        }
    }

    // --- Choices ----------------------------------------------------------------------------------------------

    private static String backCamera(CameraManager manager) throws CameraAccessException {
        for (String id : manager.getCameraIdList()) {
            Integer facing = manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
            if (facing != null && facing == CameraCharacteristics.LENS_FACING_BACK) return id;
        }
        return null;
    }

    /**
     * The frames' size and the preview's: of one aspect ratio, so both show the same field, the one closest to the
     * view's; the largest of it within {@link #MAX_FRAME} and {@link #MAX_PREVIEW}.
     */
    static Size[] sizes(StreamConfigurationMap map, float viewWidth, float viewHeight) {
        Size[] frames = map.getOutputSizes(ImageFormat.YUV_420_888);
        Size[] previews = map.getOutputSizes(SurfaceTexture.class);
        float wanted = viewWidth > 0 && viewHeight > 0 ? ratio(viewWidth, viewHeight) : 16f / 9f;
        Size bestFrame = null;
        Size bestPreview = null;
        float bestOff = Float.MAX_VALUE;
        for (Size frame : frames) {
            if (Math.max(frame.getWidth(), frame.getHeight()) > MAX_FRAME) continue;
            Size preview = largestOfRatio(previews, frame);
            if (preview == null) continue;
            float off = Math.abs(ratio(frame.getWidth(), frame.getHeight()) - wanted);
            boolean closer = off < bestOff - 0.01f;
            boolean asClose = Math.abs(off - bestOff) <= 0.01f;
            if (bestFrame == null || closer || (asClose && area(frame) > area(bestFrame))) {
                bestFrame = frame;
                bestPreview = preview;
                bestOff = off;
            }
        }
        if (bestFrame == null) {
            // No pair: the smallest frame, previewed at its own size.
            bestFrame = frames[0];
            for (Size frame : frames) if (area(frame) < area(bestFrame)) bestFrame = frame;
            bestPreview = bestFrame;
        }
        return new Size[] {bestFrame, bestPreview};
    }

    private static Size largestOfRatio(Size[] sizes, Size of) {
        Size best = null;
        for (Size size : sizes) {
            boolean same = (long) size.getWidth() * of.getHeight() == (long) size.getHeight() * of.getWidth();
            if (!same || Math.max(size.getWidth(), size.getHeight()) > MAX_PREVIEW) continue;
            if (best == null || area(size) > area(best)) best = size;
        }
        return best;
    }

    /** The long side over the short one. */
    private static float ratio(float width, float height) {
        return Math.max(width, height) / Math.min(width, height);
    }

    private static long area(Size size) {
        return (long) size.getWidth() * size.getHeight();
    }

    private static int focusMode(int[] available) {
        int[] preferred = {
            CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE,
            CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO,
            CaptureRequest.CONTROL_AF_MODE_AUTO,
        };
        if (available != null) {
            for (int mode : preferred) {
                for (int offered : available) if (offered == mode) return mode;
            }
        }
        return CaptureRequest.CONTROL_AF_MODE_OFF;
    }

    private static String deviceErrorCode(int error) {
        switch (error) {
            case CameraDevice.StateCallback.ERROR_CAMERA_IN_USE:
            case CameraDevice.StateCallback.ERROR_MAX_CAMERAS_IN_USE:
                return "EBUSY";
            case CameraDevice.StateCallback.ERROR_CAMERA_DISABLED:
                return "EACCES";
            default:
                return "EIO";
        }
    }

    private static String accessErrorCode(int reason) {
        switch (reason) {
            case CameraAccessException.CAMERA_IN_USE:
            case CameraAccessException.MAX_CAMERAS_IN_USE:
            case CameraAccessException.CAMERA_DISCONNECTED:
                return "EBUSY";
            case CameraAccessException.CAMERA_DISABLED:
                return "EACCES";
            default:
                return "EIO";
        }
    }
}
