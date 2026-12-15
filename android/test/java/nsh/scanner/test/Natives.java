package nsh.scanner.test;

/**
 * What {@code ScannerCamera} handed Rust, through the stand-ins of its native methods ({@code android/test/jni}):
 * the last frame and the last change of the view, with how many there were.
 */
final class Natives {
    static {
        System.loadLibrary("scannertest");
    }

    private Natives() {}

    /** The last call of {@code ScannerCamera.frame}. */
    static final class Frame {
        final long count;
        final int width;
        final int height;
        final int rowStride;
        final int chromaRowStride;
        final int chromaPixelStride;
        final int rotation;
        final float viewWidth;
        final float viewHeight;
        /** The bytes of each plane; -1 for a buffer that is not direct, which Rust cannot read. */
        final long lumaCapacity;
        final long uCapacity;
        final long vCapacity;
        /** The view shows the frame left for right: the front camera's. */
        final boolean mirrored;

        private Frame(double[] values) {
            count = (long) values[0];
            width = (int) values[1];
            height = (int) values[2];
            rowStride = (int) values[3];
            chromaRowStride = (int) values[4];
            chromaPixelStride = (int) values[5];
            rotation = (int) values[6];
            viewWidth = (float) values[7];
            viewHeight = (float) values[8];
            lumaCapacity = (long) values[9];
            uCapacity = (long) values[10];
            vCapacity = (long) values[11];
            mirrored = values[12] != 0;
        }

        @Override
        public String toString() {
            return "frame " + width + " × " + height + " (rows " + rowStride + " apart, chroma rows " + chromaRowStride
                    + " apart, samples " + chromaPixelStride + " apart; planes of " + lumaCapacity + ", " + uCapacity
                    + " and " + vCapacity + " bytes), turned " + rotation + "°, in a view " + viewWidth + " × "
                    + viewHeight + " dp" + (mirrored ? ", mirrored" : "");
        }
    }

    /** The last call of {@code ScannerCamera.viewChanged}. */
    static final class ViewChange {
        final long count;
        final int rotation;
        final float viewWidth;
        final float viewHeight;

        private ViewChange(double[] values) {
            count = (long) values[0];
            rotation = (int) values[1];
            viewWidth = (float) values[2];
            viewHeight = (float) values[3];
        }
    }

    static Frame frame() {
        return new Frame(frameValues());
    }

    static ViewChange viewChange() {
        return new ViewChange(viewValues());
    }

    /** Forgets the calls so far. */
    static native void reset();

    private static native double[] frameValues();

    private static native double[] viewValues();
}
