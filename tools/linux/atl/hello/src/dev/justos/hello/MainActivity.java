package dev.justos.hello;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

/** The smallest app with a window: a text and a button that counts. */
public class MainActivity extends Activity {
    private int presses;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER);
        TextView title = new TextView(this);
        title.setText("Ciao da Android su justOS");
        title.setTextSize(28);
        title.setGravity(Gravity.CENTER);
        TextView count = new TextView(this);
        count.setText("Premuto 0 volte");
        count.setTextSize(18);
        count.setGravity(Gravity.CENTER);
        Button button = new Button(this);
        button.setText("Premi");
        button.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View view) {
                presses++;
                HelloWidget.show(MainActivity.this, presses);
                count.setText("Premuto " + presses + (presses == 1 ? " volta" : " volte"));
                Log.i("justos-hello", "pressed " + presses);
            }
        });
        box.addView(title);
        box.addView(count);
        box.addView(button);
        setContentView(box);
        Log.i("justos-hello", "window ready");
    }
}
