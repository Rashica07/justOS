package dev.justos.hello;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.widget.RemoteViews;

/** The app's widget: how many times the button was pressed. */
public class HelloWidget extends AppWidgetProvider {
    @Override
    public void onUpdate(Context context, AppWidgetManager manager, int[] ids) {
        manager.updateAppWidget(ids, views(context, 0));
    }

    static void show(Context context, int presses) {
        AppWidgetManager.getInstance(context).updateAppWidget(new ComponentName(context, HelloWidget.class), views(context, presses));
    }

    private static RemoteViews views(Context context, int presses) {
        RemoteViews v = new RemoteViews(context.getPackageName(), R.layout.widget);
        v.setTextViewText(R.id.count, String.valueOf(presses));
        v.setProgressBar(R.id.bar, 10, presses, false);
        return v;
    }
}
