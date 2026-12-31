package com.omacus.notebook;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;

public final class QuickWidget extends AppWidgetProvider {
    static final String ACTION = "com.omacus.notebook.QUICK_CALCULATION";

    @Override public void onUpdate(Context context, AppWidgetManager manager, int[] ids) {
        Intent open = new Intent(context, NotebookActivity.class).setAction(ACTION);
        RemoteViews widget = new RemoteViews(context.getPackageName(), R.layout.quick);
        widget.setOnClickPendingIntent(R.id.quick,
            PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE));
        manager.updateAppWidget(ids, widget);
    }
}
