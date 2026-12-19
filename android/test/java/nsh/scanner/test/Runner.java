package nsh.scanner.test;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.Bundle;
import android.os.SystemClock;
import android.util.Log;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.Arrays;
import java.util.Comparator;

public final class Runner extends Instrumentation {
    static final String TAG = "nsh-scanner-test";

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        StringBuilder report = new StringBuilder("\n");
        int count = 0;
        int failed = 0;
        Natives.reset();
        Intent intent = new Intent(getTargetContext(), TestActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        Activity activity = startActivitySync(intent);
        Method[] tests = ScannerCameraTest.class.getDeclaredMethods();
        Arrays.sort(tests, Comparator.comparing(Method::getName));
        for (Method test : tests) {
            if (!Modifier.isPublic(test.getModifiers()) || test.getParameterTypes().length != 0) continue;
            count++;
            if (activity.isDestroyed()) activity = recreated(activity);
            Log.i(TAG, "running " + test.getName());
            Throwable failure = run(test, activity);
            boolean again = failure != null && activity.isDestroyed();
            if (again) {
                Log.w(TAG, test.getName() + " failed as the system recreated the activity, once more: " + failure);
                activity = recreated(activity);
                failure = run(test, activity);
            }
            String line;
            if (failure == null) {
                line = "ok   " + test.getName() + (again ? " (run again in the activity the system recreated)" : "");
                Log.i(TAG, line);
            } else {
                failed++;
                line = "FAIL " + test.getName() + ": " + failure;
                Log.e(TAG, line, failure);
            }
            report.append(line).append('\n');
        }
        activity.finish();
        report.append(failed == 0 ? "OK (" + count + " tests)" : "FAILURES: " + failed + " of " + count + " tests");
        report.append('\n');
        Bundle results = new Bundle();
        results.putString(Instrumentation.REPORT_KEY_STREAMRESULT, report.toString());
        finish(failed == 0 ? Activity.RESULT_OK : Activity.RESULT_CANCELED, results);
    }

    private Throwable run(Method test, Activity activity) {
        ScannerCameraTest instance = new ScannerCameraTest(this, activity);
        Throwable failure = null;
        try {
            test.invoke(instance);
        } catch (InvocationTargetException e) {
            failure = e.getCause();
        } catch (ReflectiveOperationException | RuntimeException e) {
            failure = e;
        }
        try {
            instance.tearDown();
        } catch (Throwable e) {
            if (failure == null) failure = e;
        }
        return failure;
    }

    private Activity recreated(Activity gone) {
        Log.w(TAG, "the tests' activity was destroyed");
        long end = SystemClock.uptimeMillis() + 10_000;
        while (SystemClock.uptimeMillis() < end) {
            TestActivity made = TestActivity.current;
            if (made != null && made != gone) {
                waitForIdleSync();
                return made;
            }
            SystemClock.sleep(50);
        }
        return gone;
    }
}
