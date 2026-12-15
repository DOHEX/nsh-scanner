/*
 * Rust's native methods of nsh.scanner.ScannerCamera, as the tests have
 * them: what each call of `frame` and `viewChanged` carried, the last one
 * kept for nsh.scanner.test.Natives to read. JNI binds them by name, since
 * no Rust registers them in the tests' app.
 */
#include <jni.h>
#include <pthread.h>
#include <string.h>

/* Natives.Frame's fields, in its order. */
enum {
    FRAME_COUNT,
    FRAME_WIDTH,
    FRAME_HEIGHT,
    FRAME_ROW_STRIDE,
    FRAME_CHROMA_ROW_STRIDE,
    FRAME_CHROMA_PIXEL_STRIDE,
    FRAME_ROTATION,
    FRAME_VIEW_WIDTH,
    FRAME_VIEW_HEIGHT,
    FRAME_LUMA_CAPACITY,
    FRAME_U_CAPACITY,
    FRAME_V_CAPACITY,
    FRAME_MIRRORED,
    FRAME_FIELDS
};

/* Natives.ViewChange's fields, in its order. */
enum { VIEW_COUNT, VIEW_ROTATION, VIEW_WIDTH, VIEW_HEIGHT, VIEW_FIELDS };

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static double frame_values[FRAME_FIELDS];
static double view_values[VIEW_FIELDS];

/* The bytes of a direct buffer, as Rust reads them; -1 when it is not one. */
static double capacity(JNIEnv *env, jobject buffer) {
    if (buffer == NULL || (*env)->GetDirectBufferAddress(env, buffer) == NULL) return -1;
    return (double)(*env)->GetDirectBufferCapacity(env, buffer);
}

JNIEXPORT void JNICALL Java_nsh_scanner_ScannerCamera_frame(
        JNIEnv *env,
        jclass class,
        jlong handle,
        jobject luma,
        jobject u,
        jobject v,
        jint width,
        jint height,
        jint row_stride,
        jint chroma_row_stride,
        jint chroma_pixel_stride,
        jint rotation,
        jfloat view_width,
        jfloat view_height,
        jboolean mirrored) {
    (void)class;
    (void)handle;
    double luma_capacity = capacity(env, luma);
    double u_capacity = capacity(env, u);
    double v_capacity = capacity(env, v);
    pthread_mutex_lock(&lock);
    frame_values[FRAME_COUNT] += 1;
    frame_values[FRAME_WIDTH] = width;
    frame_values[FRAME_HEIGHT] = height;
    frame_values[FRAME_ROW_STRIDE] = row_stride;
    frame_values[FRAME_CHROMA_ROW_STRIDE] = chroma_row_stride;
    frame_values[FRAME_CHROMA_PIXEL_STRIDE] = chroma_pixel_stride;
    frame_values[FRAME_ROTATION] = rotation;
    frame_values[FRAME_VIEW_WIDTH] = view_width;
    frame_values[FRAME_VIEW_HEIGHT] = view_height;
    frame_values[FRAME_LUMA_CAPACITY] = luma_capacity;
    frame_values[FRAME_U_CAPACITY] = u_capacity;
    frame_values[FRAME_V_CAPACITY] = v_capacity;
    frame_values[FRAME_MIRRORED] = mirrored;
    pthread_mutex_unlock(&lock);
}

JNIEXPORT void JNICALL Java_nsh_scanner_ScannerCamera_viewChanged(
        JNIEnv *env, jclass class, jlong handle, jint rotation, jfloat view_width, jfloat view_height) {
    (void)env;
    (void)class;
    (void)handle;
    pthread_mutex_lock(&lock);
    view_values[VIEW_COUNT] += 1;
    view_values[VIEW_ROTATION] = rotation;
    view_values[VIEW_WIDTH] = view_width;
    view_values[VIEW_HEIGHT] = view_height;
    pthread_mutex_unlock(&lock);
}

static jdoubleArray copy(JNIEnv *env, const double *values, jsize count) {
    jdoubleArray array = (*env)->NewDoubleArray(env, count);
    if (array == NULL) return NULL;
    pthread_mutex_lock(&lock);
    (*env)->SetDoubleArrayRegion(env, array, 0, count, values);
    pthread_mutex_unlock(&lock);
    return array;
}

JNIEXPORT jdoubleArray JNICALL Java_nsh_scanner_test_Natives_frameValues(JNIEnv *env, jclass class) {
    (void)class;
    return copy(env, frame_values, FRAME_FIELDS);
}

JNIEXPORT jdoubleArray JNICALL Java_nsh_scanner_test_Natives_viewValues(JNIEnv *env, jclass class) {
    (void)class;
    return copy(env, view_values, VIEW_FIELDS);
}

JNIEXPORT void JNICALL Java_nsh_scanner_test_Natives_reset(JNIEnv *env, jclass class) {
    (void)env;
    (void)class;
    pthread_mutex_lock(&lock);
    memset(frame_values, 0, sizeof frame_values);
    memset(view_values, 0, sizeof view_values);
    pthread_mutex_unlock(&lock);
}
