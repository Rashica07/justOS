package dev.justos.camera2test;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.CaptureResult;
import android.hardware.camera2.TotalCaptureResult;
import android.media.Image;
import android.media.ImageReader;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Log;
import android.util.Size;
import android.view.Gravity;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.TextureView;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.nio.ByteBuffer;
import java.util.Arrays;

/** The first camera through android.hardware.camera2: its preview on a
 * SurfaceView (left) and on a TextureView (right), the pictures in YUV to an
 * ImageReader, then a JPEG. What it sees goes to the log as "camera2-test". */
public class MainActivity extends Activity implements SurfaceHolder.Callback, TextureView.SurfaceTextureListener {
    private static final String TAG = "camera2-test";
    private SurfaceView left;
    private TextureView right;
    private TextView text;
    private Handler handler;
    private Surface leftSurface, rightSurface;
    private ImageReader yuv, jpeg;
    private Size size;
    private boolean opened;
    private int pictures;

    private void say(final String line) {
        Log.i(TAG, line);
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                text.setText(line);
            }
        });
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER);
        LinearLayout views = new LinearLayout(this);
        left = new SurfaceView(this);
        right = new TextureView(this);
        views.addView(left, new LinearLayout.LayoutParams(320, 240));
        LinearLayout.LayoutParams apart = new LinearLayout.LayoutParams(320, 240);
        apart.leftMargin = 20;
        views.addView(right, apart);
        text = new TextView(this);
        text.setTextSize(20);
        box.addView(views);
        box.addView(text);
        setContentView(box);
        HandlerThread thread = new HandlerThread("camera");
        thread.start();
        handler = new Handler(thread.getLooper());
        left.getHolder().addCallback(this);
        right.setSurfaceTextureListener(this);
        if (checkSelfPermission("android.permission.CAMERA") != 0)
            requestPermissions(new String[] {"android.permission.CAMERA"}, 1);
        say("window ready");
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        Log.i(TAG, "surface created");
        leftSurface = holder.getSurface();
        open();
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {}

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {}

    @Override
    public void onSurfaceTextureAvailable(SurfaceTexture texture, int width, int height) {
        Log.i(TAG, "texture available " + width + "x" + height);
        rightSurface = new Surface(texture);
        open();
    }

    @Override
    public void onSurfaceTextureSizeChanged(SurfaceTexture texture, int width, int height) {}

    @Override
    public boolean onSurfaceTextureDestroyed(SurfaceTexture texture) {
        return true;
    }

    @Override
    public void onSurfaceTextureUpdated(SurfaceTexture texture) {}

    private void open() {
        if (opened || leftSurface == null || rightSurface == null)
            return;
        opened = true;
        try {
            CameraManager manager = (CameraManager)getSystemService(CAMERA_SERVICE);
            String id = manager.getCameraIdList()[0];
            CameraCharacteristics c = manager.getCameraCharacteristics(id);
            size = c.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP).getOutputSizes(ImageFormat.YUV_420_888)[0];
            say("camera " + id + " up to " + size);
            manager.openCamera(id, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice camera) {
                    Log.i(TAG, "opened");
                    start(camera);
                }

                @Override
                public void onDisconnected(CameraDevice camera) {
                    say("disconnected");
                    camera.close();
                }

                @Override
                public void onError(CameraDevice camera, int error) {
                    say("error " + error);
                    camera.close();
                }

                @Override
                public void onClosed(CameraDevice camera) {
                    Log.i(TAG, "closed");
                }
            }, handler);
        } catch (Exception e) {
            Log.e(TAG, "open", e);
        }
    }

    private void start(final CameraDevice camera) {
        yuv = ImageReader.newInstance(size.getWidth(), size.getHeight(), ImageFormat.YUV_420_888, 2);
        yuv.setOnImageAvailableListener(new ImageReader.OnImageAvailableListener() {
            @Override
            public void onImageAvailable(ImageReader reader) {
                try (Image image = reader.acquireLatestImage()) {
                    if (image != null && ++pictures == 10)
                        say("yuv " + stripes(image));
                }
            }
        }, handler);
        jpeg = ImageReader.newInstance(size.getWidth(), size.getHeight(), ImageFormat.JPEG, 1);
        jpeg.setOnImageAvailableListener(new ImageReader.OnImageAvailableListener() {
            @Override
            public void onImageAvailable(ImageReader reader) {
                try (Image image = reader.acquireNextImage()) {
                    ByteBuffer buffer = image.getPlanes()[0].getBuffer();
                    byte[] bytes = new byte[buffer.remaining()];
                    buffer.get(bytes);
                    Bitmap b = BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
                    say("jpeg " + bytes.length + " bytes, " + (b == null ? "not decoded" : b.getWidth() + "x" + b.getHeight()));
                }
            }
        }, handler);
        try {
            camera.createCaptureSession(Arrays.asList(leftSurface, rightSurface, yuv.getSurface(), jpeg.getSurface()), new CameraCaptureSession.StateCallback() {
                @Override
                public void onConfigured(CameraCaptureSession session) {
                    Log.i(TAG, "configured");
                    preview(camera, session);
                }

                @Override
                public void onConfigureFailed(CameraCaptureSession session) {
                    say("configure failed");
                }
            }, handler);
        } catch (Exception e) {
            Log.e(TAG, "session", e);
        }
    }

    private void preview(final CameraDevice camera, final CameraCaptureSession session) {
        try {
            CaptureRequest.Builder b = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            b.addTarget(leftSurface);
            b.addTarget(rightSurface);
            b.addTarget(yuv.getSurface());
            session.setRepeatingRequest(b.build(), new CameraCaptureSession.CaptureCallback() {
                private int done;

                @Override
                public void onCaptureCompleted(CameraCaptureSession s, CaptureRequest request, TotalCaptureResult result) {
                    if (++done == 20)
                        still(camera, session);
                    if (done == 40)
                        Log.i(TAG, "preview goes on, frame " + result.getFrameNumber() + ", exposure state " + result.get(CaptureResult.CONTROL_AE_STATE));
                }
            }, handler);
        } catch (Exception e) {
            Log.e(TAG, "preview", e);
        }
    }

    private void still(CameraDevice camera, CameraCaptureSession session) {
        try {
            CaptureRequest.Builder b = camera.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
            b.addTarget(jpeg.getSurface());
            session.capture(b.build(), null, handler);
        } catch (Exception e) {
            Log.e(TAG, "still", e);
        }
    }

    /** The Y, U and V in the middle of each quarter of the picture. */
    private static String stripes(Image image) {
        StringBuilder out = new StringBuilder(image.getWidth() + "x" + image.getHeight());
        for (int i = 0; i < 4; i++) {
            int x = image.getWidth() * (2 * i + 1) / 8, y = image.getHeight() / 2;
            for (int p = 0; p < 3; p++) {
                Image.Plane plane = image.getPlanes()[p];
                int half = p == 0 ? 1 : 2;
                out.append(p == 0 ? " " : ",").append(plane.getBuffer().get(y / half * plane.getRowStride() + x / half * plane.getPixelStride()) & 255);
            }
        }
        return out.toString();
    }
}
