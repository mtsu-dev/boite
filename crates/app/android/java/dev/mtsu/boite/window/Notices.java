package dev.mtsu.boite.window;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.service.notification.StatusBarNotification;
import android.util.Log;
import java.util.List;
import java.util.function.Predicate;
import org.json.JSONException;
import org.json.JSONObject;

/** The notifications of the phone, whoever brought them: {@link Push}, or the window while it is there. */
final class Notices {
    static final String THREAD = "thread";
    static final String CORE = "core";
    /** What a person turns on or off for itself in the settings of the phone: what waits for them, and the rest. */
    private static final String CALLS = "calls";
    private static final String TELLS = "tells";

    private Notices() {}

    private static NotificationManager all(Context app) {
        return app.getSystemService(NotificationManager.class);
    }

    /** Shows one that {@code Shows} of {@code src/android/sealed.rs} wrote, in the place of an older one of its name. */
    static void shows(Context app, String written) {
        JSONObject notice;
        try {
            notice = new JSONObject(written);
        } catch (JSONException none) {
            Log.w("boite", "a notification was not read");
            return;
        }
        NotificationManager all = all(app);
        all.createNotificationChannels(List.of(
                new NotificationChannel(CALLS, app.getString(name(app, "calls")), NotificationManager.IMPORTANCE_HIGH),
                new NotificationChannel(TELLS, app.getString(name(app, "tells")), NotificationManager.IMPORTANCE_DEFAULT)));
        String tag = notice.optString("tag");
        String thread = notice.isNull(THREAD) ? null : notice.optString(THREAD);
        String core = notice.isNull(CORE) ? null : notice.optString(CORE);
        // Each has an address of its own, or the last one would lead where they all do.
        Intent opens = new Intent(app, Main.class)
                .setIdentifier(tag)
                .putExtra(THREAD, thread)
                .putExtra(CORE, core)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        Bundle about = new Bundle();
        about.putString(THREAD, thread);
        about.putString(CORE, core);
        String body = notice.optString("body");
        boolean calls = notice.optBoolean("calls");
        Notification shown = new Notification.Builder(app, calls ? CALLS : TELLS)
                .setSmallIcon(app.getResources().getIdentifier("notice", "drawable", app.getPackageName()))
                .setContentTitle(notice.optString("title"))
                .setContentText(body)
                .setStyle(new Notification.BigTextStyle().bigText(body))
                .setCategory(calls ? Notification.CATEGORY_MESSAGE : Notification.CATEGORY_STATUS)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setContentIntent(PendingIntent.getActivity(
                        app, 0, opens, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT))
                .setAutoCancel(true)
                .addExtras(about)
                .build();
        all.notify(tag, 0, shown);
    }

    private static int name(Context app, String name) {
        return app.getResources().getIdentifier(name, "string", app.getPackageName());
    }

    static void hides(Context app, String tag) {
        all(app).cancel(tag, 0);
    }

    /** Takes away what leads to this conversation. */
    static void seen(Context app, String thread) {
        hides(app, one -> thread.equals(one.getNotification().extras.getString(THREAD)));
    }

    /** Takes away what waited for an answer on this machine, but for what still does. That of the phone has no name. */
    static void settles(Context app, String core, List<String> waiting) {
        hides(app, one -> {
            String of = one.getNotification().extras.getString(CORE, "");
            boolean asks = one.getTag() != null && one.getTag().startsWith("request-");
            return asks && of.equals(core) && !waiting.contains(one.getTag());
        });
    }

    private static void hides(Context app, Predicate<StatusBarNotification> which) {
        for (StatusBarNotification one : all(app).getActiveNotifications()) {
            if (which.test(one)) {
                all(app).cancel(one.getTag(), one.getId());
            }
        }
    }
}
