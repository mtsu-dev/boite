package dev.mtsu.boite.window;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.os.RemoteException;
import android.util.Log;
import java.util.function.Consumer;

/**
 * What Google Play services brings while the window may be closed. It is asked as a browser asks it for one of its pages,
 * without the library of Google: the core signs what it sends with a key of its own, so Boite has no account there.
 */
public final class Push extends BroadcastReceiver {
    static {
        System.loadLibrary("app");
    }

    private static final String GOOGLE = "com.google.android.gms";
    /** Before the name of one that a page of a browser would have. */
    private static final String PAGE = "wp:";
    /** Before the same name when it is asked for, and again in the answer, before what Google calls this phone. */
    private static final String KIND = "0:";
    /** A question that has an answer, in the way that the service is spoken to. */
    private static final int ASKS = 1;
    /** How long that takes to come, in milliseconds. */
    private static final int ANSWERS = 30_000;

    /** What this one was brought, as {@link Notices#shows} takes it. Nothing if it is for another, no text if it is read. */
    private static native String opens(String folder, String name, byte[] sealed);

    @Override
    public void onReceive(Context app, Intent given) {
        if (isOrderedBroadcast()) {
            setResultCode(Activity.RESULT_OK);
        }
        String name = given.getStringExtra("subtype");
        byte[] sealed = given.getByteArrayExtra("rawData");
        if (name == null || sealed == null || !name.startsWith(PAGE)) {
            return;
        }
        String notice = opens(app.getFilesDir().getPath(), name.substring(PAGE.length()), sealed);
        if (notice == null) {
            Log.w("boite", "a notification was not for this phone");
        } else if (!notice.isEmpty()) {
            Notices.shows(app, notice);
        }
    }

    static boolean carries(Context app) {
        try {
            return app.getPackageManager().getApplicationInfo(GOOGLE, 0).enabled;
        } catch (PackageManager.NameNotFoundException none) {
            return false;
        }
    }

    /** Has it take what this sender sends to the one with this name, whose name there is said, or take no more of it. */
    static void reaches(Context app, String sender, String name, boolean gone, Consumer<String> then) {
        Bundle about = new Bundle();
        about.putString("scope", "GCM");
        about.putString("sender", sender);
        about.putString("subscription", sender);
        about.putString("X-subscription", sender);
        about.putString("subtype", PAGE + name);
        about.putString("X-subtype", PAGE + name);
        about.putString("kid", KIND + name);
        if (gone) {
            about.putString("delete", "1");
        }
        Bundle all = new Bundle();
        all.putBoolean("oneWay", false);
        all.putString("pkg", app.getPackageName());
        all.putBundle("data", about);
        Message asks = Message.obtain(null, ASKS, 1, 0);
        asks.setData(all);
        var way = new ServiceConnection() {
            @Override
            public void onServiceConnected(ComponentName service, IBinder there) {
                asks.replyTo = new Messenger(new Handler(Looper.getMainLooper(), answer -> {
                    ends(answer.getData().getBundle("data"));
                    return true;
                }));
                try {
                    new Messenger(there).send(asks);
                } catch (RemoteException | RuntimeException error) {
                    Log.w("boite", "Google Play services were not asked", error);
                    ends(null);
                }
            }

            @Override
            public void onServiceDisconnected(ComponentName service) {
                ends(null);
            }

            @Override
            public void onBindingDied(ComponentName service) {
                ends(null);
            }

            @Override
            public void onNullBinding(ComponentName service) {
                ends(null);
            }

            private final Handler late = new Handler(Looper.getMainLooper());
            private boolean ended;

            {
                late.postDelayed(() -> ends(null), ANSWERS);
            }

            private void ends(Bundle said) {
                if (ended) {
                    return;
                }
                ended = true;
                late.removeCallbacksAndMessages(null);
                app.unbindService(this);
                String given = said == null ? null : said.getString("registration_id");
                if (given == null) {
                    Log.w("boite", "Google Play services said " + (said == null ? "nothing" : said.getString("error")));
                } else if (given.startsWith(KIND + name + ":")) {
                    given = given.substring(KIND.length() + name.length() + 1);
                } else if (given.startsWith(KIND) || given.contains("|")) {
                    Log.w("boite", "Google Play services gave a name that is not read here");
                    given = null;
                }
                then.accept(given);
            }
        };
        Intent service = new Intent("com.google.android.c2dm.intent.REGISTER").setPackage(GOOGLE);
        boolean goes = false;
        try {
            goes = app.bindService(service, way, Context.BIND_AUTO_CREATE);
        } catch (SecurityException none) {
            Log.w("boite", "Google Play services take nothing from this app", none);
        }
        if (!goes) {
            way.ends(null);
        }
    }
}
