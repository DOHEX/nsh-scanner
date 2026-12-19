package nsh.scanner.test;

import android.app.Activity;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.WindowManager;

public final class TestActivity extends Activity {
    static volatile TestActivity current;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        current = this;
        if (Build.VERSION.SDK_INT >= 27) {
            setShowWhenLocked(true);
            setTurnScreenOn(true);
        }
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        Log.i(Runner.TAG, "activity created");
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (current == this) current = null;
        Log.i(Runner.TAG, "activity destroyed");
    }
}
