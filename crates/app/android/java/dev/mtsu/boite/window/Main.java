package dev.mtsu.boite.window;

import android.Manifest;
import android.app.Activity;
import android.app.DownloadManager;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.ComponentName;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Insets;
import android.graphics.Rect;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.Uri;
import android.os.Bundle;
import android.os.Process;
import android.os.SystemClock;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.text.TextUtils;
import android.util.Log;
import android.view.Display;
import android.view.HapticFeedbackConstants;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import android.window.OnBackInvokedDispatcher;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.URLConnection;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;

/**
 * The window of Boite, drawn by the program in {@code crates/app}. Here is only what Android gives to nothing but Java:
 * its keyboard, what its bars take of the screen, the step back, the clipboard and the files that a person chooses.
 * {@code src/android/java.rs} is the other side.
 */
public final class Main extends NativeActivity {
    static {
        System.loadLibrary("app");
    }

    private static final int FILES = 1;
    /** What is done with a file among the downloads, as {@code Views} has them in {@code java.rs}. */
    private static final int DOWNLOADS = 1;
    private static final int SEND = 2;
    private static final int NOTICES = 2;
    /** As many files as go with one message. */
    private static final int MOST = 50;
    /** The letters of all that waits: another app can give more again and again. */
    private static final int LONGEST = 1_000_000;
    /** The letters that the system keeps for an application it ends, which has little room for them. */
    private static final int KEEPS = 100_000;
    private static final String TEXT = "text";
    private static final String STREAMS = "files";
    private static final String CUT = "cut";
    private static final String REST = "rest";
    /** How long a window without a picture is waited for, in milliseconds. */
    private static final int WAITS = 5000;

    /**
     * How long the window is drawn fast after a finger was last heard of, in milliseconds: what it threw moves on by
     * itself for up to three seconds, and one that lifts is said up to a second late.
     */
    private static final int RESTS = 4000;

    private Keys keys;
    /** What the window is drawn on, and how many pictures a second it asks for, or 0 for as many as Android likes. */
    private Surface surface;
    private float pace;
    private final Runnable rests = () -> paces(0);
    /** The bars follow the keyboard while it moves. */
    private boolean moves;
    /** What another app gave and that is in no box yet: the system can end this one before the person chose. */
    private String text = "";
    private final ArrayList<Uri> streams = new ArrayList<>();
    /** Whether some of it was lost with the one before, and how many files were too many from the start. */
    private boolean cut;
    private int rest;
    /** Whether the person had said no to notifications as they were asked again. */
    private boolean refusedBefore;
    /** What says to a reader of the screen what is in the window, while there is one. */
    private View heard;
    /** Whether the first picture of the window is there. */
    private volatile boolean drawn;

    static native void written(String text, int from, int to, int began, int ended, int serial);

    static native void pressed(int key, int serial);

    static native void pasted(String text, int serial);

    /** What was written in a shell, which has no text of its own. */
    static native void typed(String text, int serial);

    /** What a field has now, with what was written in it since it had what {@code had} says. */
    static native String both(String had, String here, String written);

    /** What is taken of each side, in pixels, and whether the keyboard is there or on its way. */
    private static native void around(int left, int top, int right, int bottom, int typed);

    private static native void looks(int dark);

    /** Comes back once the window wrote down what is in it. */
    private static native void leaves();

    private static native void returns();

    private static native void reaches();

    private static native void back();

    // One thread reads the files that were chosen or given at once: each goes over in parts, then it is named.

    /** Takes this much of a part, unless the file is too large by now or nobody wants it. */
    private static native int part(int share, byte[] part, int had);

    /** Has what came of a file, or nothing of one that is not whole. Says whether another one is still wanted. */
    private static native int file(int share, String name, int whole);

    /** The files that the person chose are read. */
    private static native void files();

    /**
     * Another app gave a text and so many files, which come under the number that this says, and so many more, of which
     * none is read. Some of it can be lost since. The number is below zero when nothing else waits.
     */
    private static native int begins(String text, int files, int rest, int cut);

    /** Whether something that another app gave is in no box yet. */
    private static native int waits();

    /** Somebody reads the screen, from this view, or nobody does any more. */
    private static native void heard(View all);

    /** Where the reader of the screen is in that view, or a place without a size when it is nowhere. */
    private static native void rests(int left, int top, int right, int bottom);

    /** Whether the person lets this app show notifications, or less than nothing when they were not asked to the end. */
    private static native void allowed(int is);

    /** What Google calls this phone for the one with this name, or nothing. */
    private static native void reached(String name, String given);

    /** The notification with this name was pressed, on this conversation if there is one, and on this machine. */
    private static native void leads(String thread, String core, String tag);

    @Override
    protected void onCreate(Bundle kept) {
        // The window begins in what follows, on the conversation that was pressed.
        if (kept == null) {
            leads(getIntent());
        }
        super.onCreate(kept);
        if (kept == null) {
            takes(getIntent());
        } else if (kept.containsKey(STREAMS)) {
            gives(kept.getString(TEXT), kept.getParcelableArrayList(STREAMS, Uri.class), kept.getInt(REST), kept.getBoolean(CUT));
        }
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().setNavigationBarContrastEnforced(false);
        getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        keys = new Keys(this);
        addContentView(keys, new ViewGroup.LayoutParams(1, 1));
        View all = getWindow().getDecorView();
        // What Android shows while the application starts stays until there is a picture, or the screen is black until then.
        long late = SystemClock.uptimeMillis() + WAITS;
        all.getViewTreeObserver().addOnPreDrawListener(new ViewTreeObserver.OnPreDrawListener() {
            @Override
            public boolean onPreDraw() {
                if (!drawn && SystemClock.uptimeMillis() < late) {
                    return false;
                }
                all.getViewTreeObserver().removeOnPreDrawListener(this);
                return true;
            }
        });
        all.setOnApplyWindowInsetsListener((view, insets) -> {
            if (!moves) {
                around(insets);
            }
            return insets;
        });
        all.setWindowInsetsAnimationCallback(
                new WindowInsetsAnimation.Callback(WindowInsetsAnimation.Callback.DISPATCH_MODE_STOP) {
                    @Override
                    public void onPrepare(WindowInsetsAnimation animation) {
                        moves |= (animation.getTypeMask() & WindowInsets.Type.ime()) != 0;
                    }

                    @Override
                    public WindowInsets onProgress(WindowInsets insets, List<WindowInsetsAnimation> running) {
                        around(insets);
                        return insets;
                    }

                    @Override
                    public void onEnd(WindowInsetsAnimation animation) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                            moves = false;
                            WindowInsets now = all.getRootWindowInsets();
                            if (now != null) {
                                around(now);
                            }
                        }
                    }
                });
        looks(getResources().getConfiguration());
        AccessibilityManager readers = getSystemService(AccessibilityManager.class);
        readers.addAccessibilityStateChangeListener(this::reads);
        reads(readers.isEnabled());
        readers.addTouchExplorationStateChangeListener(by -> {
            if (heard != null) {
                heard.invalidate();
            }
        });
        getOnBackInvokedDispatcher()
                .registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, Main::back);
        getSystemService(ConnectivityManager.class)
                .registerDefaultNetworkCallback(
                        new ConnectivityManager.NetworkCallback() {
                            @Override
                            public void onAvailable(Network network) {
                                reaches();
                            }
                        });
    }

    private void reads(boolean somebody) {
        if (somebody == (heard != null)) {
            return;
        }
        View had = heard;
        heard = somebody ? new Heard(this) : null;
        if (somebody) {
            int all = ViewGroup.LayoutParams.MATCH_PARENT;
            addContentView(heard, new ViewGroup.LayoutParams(all, all));
        } else {
            ((ViewGroup) had.getParent()).removeView(had);
        }
        heard(heard);
    }

    /**
     * What a reader of the screen has of the window. The phone rings the thing that the reader is at in what it draws of a
     * view, and it draws nothing of this window: it has this one drawn again each time, which is when it is told where.
     */
    private static final class Heard extends View {
        Heard(Main window) {
            super(window);
        }

        @Override
        public void invalidate() {
            super.invalidate();
            Rect place = at();
            // A frame may end between both, and with it another thing be where that one was.
            for (int turn = 0; turn < 3; turn++) {
                rests(place.left, place.top, place.right, place.bottom);
                Rect now = at();
                if (now.equals(place)) {
                    return;
                }
                place = now;
            }
            rests(place.left, place.top, place.right, place.bottom);
        }

        /** Where the reader is, in this view. Empty when it is at nothing. */
        private Rect at() {
            AccessibilityNodeProvider all = getAccessibilityNodeProvider();
            // Who does not explore by touch is no such reader, as for the ring of Android.
            boolean by = getContext().getSystemService(AccessibilityManager.class).isTouchExplorationEnabled();
            AccessibilityNodeInfo at = all == null || !by ? null : all.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY);
            Rect place = new Rect();
            if (at != null) {
                at.getBoundsInScreen(place);
                int[] own = new int[2];
                getLocationOnScreen(own);
                place.offset(-own[0], -own[1]);
            }
            return place;
        }
    }

    private void around(WindowInsets insets) {
        int bars = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
        Insets all = insets.getInsets(bars | WindowInsets.Type.ime());
        WindowInsets now = getWindow().getDecorView().getRootWindowInsets();
        boolean typed = now != null && now.isVisible(WindowInsets.Type.ime());
        around(all.left, all.top, all.right, all.bottom, typed ? 1 : 0);
    }

    private static void looks(Configuration now) {
        looks((now.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES ? 1 : 0);
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        looks(now);
    }

    /** Hears of a notification that was pressed. The list of the last applications gives an old one again. */
    private static void leads(Intent given) {
        boolean old = (given.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
        try {
            if (!old && given.hasExtra(Notices.THREAD)) {
                leads(given.getStringExtra(Notices.THREAD), given.getStringExtra(Notices.CORE), given.getIdentifier());
            }
        } catch (RuntimeException wrong) {
            // Another app can put in it what does not unpack.
        }
    }

    @Override
    protected void onNewIntent(Intent given) {
        super.onNewIntent(given);
        leads(given);
        takes(given);
    }

    @Override
    protected void onSaveInstanceState(Bundle kept) {
        super.onSaveInstanceState(kept);
        if (waits() == 0) {
            return;
        }
        ArrayList<Uri> some = new ArrayList<>();
        int room = KEEPS;
        for (Uri one : streams) {
            room -= one.toString().length();
            if (room < 0 || some.size() == MOST) {
                break;
            }
            some.add(one);
        }
        boolean fits = text.length() < KEEPS;
        kept.putString(TEXT, fits ? text : "");
        kept.putParcelableArrayList(STREAMS, some);
        kept.putInt(REST, rest);
        kept.putBoolean(CUT, cut || !fits || some.size() < streams.size());
    }

    /** Reads what another app gives, which can say anything. */
    private void takes(Intent given) {
        boolean several = Intent.ACTION_SEND_MULTIPLE.equals(given.getAction());
        boolean old = (given.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
        if (old || !several && !Intent.ACTION_SEND.equals(given.getAction())) {
            return;
        }
        List<Uri> all = new ArrayList<>();
        String text = "";
        try {
            List<CharSequence> texts = several ? given.getCharSequenceArrayListExtra(Intent.EXTRA_TEXT) : null;
            if (texts != null) {
                texts.removeIf(one -> one == null);
            }
            CharSequence said = texts == null
                    ? given.getCharSequenceExtra(Intent.EXTRA_TEXT)
                    : TextUtils.join("\n", texts);
            String about = given.getStringExtra(Intent.EXTRA_SUBJECT);
            text = said == null ? "" : said.toString();
            // A browser gives an address, and says beside it of what.
            if (about != null && !text.isEmpty() && !text.contains(about)) {
                text = about + "\n" + text;
            }
            if (several && given.hasExtra(Intent.EXTRA_STREAM)) {
                all.addAll(given.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri.class));
            } else if (!several && given.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class) != null) {
                all.add(given.getParcelableExtra(Intent.EXTRA_STREAM, Uri.class));
            }
        } catch (RuntimeException wrong) {
            Log.w("boite", "another app gave what cannot be read", wrong);
        }
        all.removeIf(file -> file == null);
        gives(text, all, 0, false);
    }

    /** Says that it is there before it is read: the person chooses meanwhile. */
    private void gives(String given, List<Uri> files, int more, boolean lost) {
        if (given.isBlank() && files.isEmpty() && !lost) {
            return;
        }
        // All that waits goes with one message.
        boolean alone = waits() == 0;
        boolean fits = given.isBlank() || given.length() <= LONGEST - (alone ? 0 : text.length());
        String said = given.isBlank() || !fits ? "" : whole(given);
        List<Uri> all = files.subList(0, Math.min(files.size(), MOST - (alone ? 0 : streams.size())));
        more += files.size() - all.size();
        lost |= !fits;
        int share = begins(said, all.size(), more, lost ? 1 : 0);
        if (share < 0) {
            text = "";
            streams.clear();
            rest = 0;
            cut = false;
        }
        cut |= lost;
        rest += more;
        text += text.isEmpty() || said.isEmpty() ? said : "\n" + said;
        streams.addAll(all);
        // The files that a person chooses have no number.
        if (share != 0) {
            reads(Math.abs(share), all);
        }
    }

    /** Without the halves of letters that another app may leave, which no text of the window can have. */
    private static String whole(String given) {
        return new String(given.getBytes(StandardCharsets.UTF_8), StandardCharsets.UTF_8);
    }

    @Override
    public void onRequestPermissionsResult(int asked, String[] names, int[] said) {
        if (asked == NOTICES) {
            // Android gives the same answer for somebody who left without a word, and nothing else changes then.
            boolean refused = refusedBefore != refuses();
            allowed(may() ? 1 : said.length == 0 || !refused ? -1 : 0);
        } else {
            super.onRequestPermissionsResult(asked, names, said);
        }
    }

    @Override
    protected void onPause() {
        leaves();
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        returns();
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        surface = holder.getSurface();
        pace = 0;
        super.surfaceCreated(holder);
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        // The same one may come back when the person does so at once.
        paces(0);
        surface = null;
        super.surfaceDestroyed(holder);
    }

    /** The loop of the window begins once in a process: the next activity has a new one. */
    @Override
    protected void onDestroy() {
        Process.killProcess(Process.myPid());
    }

    // What follows is called from the thread of the window.

    /** Has the keyboard write in this field, or in none. */
    void field(int kind, String text, String had, int from, int to, int serial) {
        runOnUiThread(() -> keys.field(kind, text, had, from, to, serial));
    }

    /** Hears that the first picture is there. */
    void drawn() {
        drawn = true;
        reportFullyDrawn();
    }

    /** Hears that a finger moves what is in the window, which is then drawn as often as the screen can. */
    void moves() {
        runOnUiThread(() -> {
            View all = getWindow().getDecorView();
            all.removeCallbacks(rests);
            all.postDelayed(rests, RESTS);
            paces(fastest());
        });
    }

    /** How often the screen can show a picture without another size of them. */
    private float fastest() {
        Display screen = getDisplay();
        float most = 0;
        if (screen != null) {
            Display.Mode now = screen.getMode();
            for (Display.Mode one : screen.getSupportedModes()) {
                boolean same = one.getPhysicalWidth() == now.getPhysicalWidth()
                        && one.getPhysicalHeight() == now.getPhysicalHeight();
                most = same ? Math.max(most, one.getRefreshRate()) : most;
            }
        }
        return most;
    }

    /** What saves the battery, and a person who chose fewer, are heard before this. */
    private void paces(float wanted) {
        if (wanted != pace && surface != null && surface.isValid()) {
            pace = wanted;
            surface.setFrameRate(
                    pace, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT, Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS);
        }
    }

    /** Leaves the window as the home button does. */
    void goes() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    /** Whether what is under the bars is light, which they are drawn over. */
    void bars(int light) {
        int both = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
        runOnUiThread(() -> {
            WindowInsetsController bars = getWindow().getInsetsController();
            if (bars != null) {
                bars.setSystemBarsAppearance(light == 1 ? both : 0, both);
            }
        });
    }

    void lights(int wanted) {
        int flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
        runOnUiThread(() -> getWindow().setFlags(wanted == 1 ? flag : 0, flag));
    }

    /** Moves the phone under a finger that rested, if the person has it do so. */
    void taps() {
        runOnUiThread(() -> getWindow().getDecorView().performHapticFeedback(HapticFeedbackConstants.LONG_PRESS));
    }

    void opens(String address) {
        runOnUiThread(() -> {
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(address)));
            } catch (RuntimeException none) {
                Log.w("boite", "nothing opens such an address");
            }
        });
    }

    void copies(String text) {
        runOnUiThread(() -> clips(text));
    }

    void clips(String text) {
        try {
            getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Boite", text));
        } catch (RuntimeException large) {
            Log.w("boite", "a text was not copied", large);
        }
    }

    /** What was copied, for a press that asks for it. */
    String copied() {
        FutureTask<String> asks = new FutureTask<>(this::clip);
        runOnUiThread(asks);
        try {
            return asks.get(500, TimeUnit.MILLISECONDS);
        } catch (Exception none) {
            return "";
        }
    }

    String clip() {
        ClipboardManager board = getSystemService(ClipboardManager.class);
        ClipData clip = board.getPrimaryClip();
        ClipDescription about = board.getPrimaryClipDescription();
        if (clip == null || about == null || clip.getItemCount() == 0) {
            return "";
        }
        CharSequence text = clip.getItemAt(0).coerceToText(this);
        return text == null ? "" : text.toString();
    }

    /** Whether the phone has what brings notifications to an app that is closed. */
    boolean carries() {
        return Push.carries(this);
    }

    boolean may() {
        return checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED;
    }

    /** Whether the person said no once, and may still be asked. */
    private boolean refuses() {
        return shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS);
    }

    void allows() {
        runOnUiThread(() -> {
            if (may()) {
                allowed(1);
            } else {
                refusedBefore = refuses();
                requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, NOTICES);
            }
        });
    }

    void reaches(String sender, String name, int gone) {
        runOnUiThread(() -> Push.reaches(getApplicationContext(), sender, name, gone == 1, given -> {
            if (gone == 0) {
                reached(name, given);
            }
        }));
    }

    void shows(String notice) {
        Notices.shows(this, notice);
    }

    void hides(String tag) {
        Notices.hides(this, tag);
    }

    void seen(String thread) {
        Notices.seen(this, thread);
    }

    void settles(String core, String waiting) {
        Notices.settles(this, core, waiting == null ? null : List.of(waiting.split(" ")));
    }

    void chooses(String kind, int several) {
        Intent asks = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(kind)
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, several == 1);
        runOnUiThread(() -> {
            try {
                startActivityForResult(asks, FILES);
            } catch (RuntimeException none) {
                files();
            }
        });
    }

    @Override
    protected void onActivityResult(int asked, int result, Intent given) {
        if (asked != FILES) {
            super.onActivityResult(asked, result, given);
            return;
        }
        List<Uri> all = new ArrayList<>();
        if (result == Activity.RESULT_OK && given != null) {
            ClipData several = given.getClipData();
            for (int at = 0; several != null && at < several.getItemCount(); at++) {
                all.add(several.getItemAt(at).getUri());
            }
            if (several == null && given.getData() != null) {
                all.add(given.getData());
            }
        }
        reads(0, all);
    }

    /** Reads these files one after the other, which another app gave under this number, or the person chose. */
    private void reads(int share, List<Uri> all) {
        new Thread(() -> {
            boolean wanted = true;
            for (int at = 0; at < all.size() && wanted; at++) {
                Uri one = all.get(at);
                boolean whole = read(share, one);
                wanted = file(share, whole(called(one)), whole ? 1 : 0) == 1;
            }
            if (share == 0) {
                files();
            }
        }, "files").start();
    }

    private String called(Uri file) {
        String[] name = {OpenableColumns.DISPLAY_NAME};
        try (Cursor row = getContentResolver().query(file, name, null, null, null)) {
            if (row != null && row.moveToFirst() && row.getString(0) != null) {
                return row.getString(0);
            }
        } catch (RuntimeException none) {
            Log.w("boite", "a file has no name");
        }
        String last = file.getLastPathSegment();
        return last == null ? "file" : last;
    }

    /**
     * Whether all of it was read: one that is far takes its time, and one can be too large. A path of the disk could be
     * one of this app, which no other one is to have it read: only what is served is.
     */
    private boolean read(int share, Uri file) {
        if (!ContentResolver.SCHEME_CONTENT.equals(file.getScheme())) {
            return false;
        }
        try (InputStream from = getContentResolver().openInputStream(file)) {
            byte[] part = new byte[1 << 16];
            for (int had = from.read(part); had >= 0; had = from.read(part)) {
                if (part(share, part, had) == 0) {
                    return false;
                }
            }
            return true;
        } catch (Exception none) {
            return false;
        }
    }

    private static Uri saved(long number) {
        return ContentUris.withAppendedId(MediaStore.Downloads.EXTERNAL_CONTENT_URI, number);
    }

    /** Whether what was saved with this number is still there. */
    boolean keeps(long number) {
        String[] about = {MediaStore.MediaColumns.IS_TRASHED};
        try (Cursor row = getContentResolver().query(saved(number), about, null, null, null)) {
            return row != null && row.moveToFirst() && row.getInt(0) == 0;
        } catch (RuntimeException none) {
            return false;
        }
    }

    /** Opens what was saved with this number, shows the downloads where it is, or has another app get it. */
    void views(long number, int how) {
        Uri there = saved(number);
        Intent all = new Intent(DownloadManager.ACTION_VIEW_DOWNLOADS);
        Intent one = new Intent(Intent.ACTION_VIEW, there).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (how == SEND) {
            String kind = getContentResolver().getType(there);
            Intent sends = new Intent(Intent.ACTION_SEND)
                    .setType(kind == null ? "application/octet-stream" : kind)
                    .putExtra(Intent.EXTRA_STREAM, there);
            // What the list of apps shows of it is read through this.
            sends.setClipData(ClipData.newRawUri(null, there));
            sends(sends.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION));
            return;
        }
        runOnUiThread(() -> {
            for (Intent asks : how == DOWNLOADS ? List.of(all) : List.of(one, all)) {
                try {
                    startActivity(asks);
                    return;
                } catch (RuntimeException none) {
                    Log.w("boite", "nothing opens such a file");
                }
            }
        });
    }

    /** Has the person choose the app that gets this text. */
    void says(String text) {
        sends(new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text));
    }

    private void sends(Intent given) {
        // This one would only give it to itself.
        Intent asks = Intent.createChooser(given, null)
                .putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, new ComponentName[] {getComponentName()});
        runOnUiThread(() -> {
            try {
                startActivity(asks);
            } catch (RuntimeException large) {
                Log.w("boite", "nothing was given to another app", large);
            }
        });
    }

    /** Puts a file among the downloads of the phone. Gives its number there and its name, or nothing. */
    String saves(String path, String name) {
        ContentResolver all = getContentResolver();
        String kind = URLConnection.guessContentTypeFromName(name);
        ContentValues about = new ContentValues();
        about.put(MediaStore.MediaColumns.DISPLAY_NAME, name);
        about.put(MediaStore.MediaColumns.MIME_TYPE, kind == null ? "application/octet-stream" : kind);
        about.put(MediaStore.MediaColumns.IS_PENDING, 1);
        Uri there = null;
        try {
            there = all.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, about);
            try (OutputStream to = all.openOutputStream(there)) {
                Files.copy(new File(path).toPath(), to);
            }
            about.clear();
            about.put(MediaStore.MediaColumns.IS_PENDING, 0);
            all.update(there, about, null, null);
            return ContentUris.parseId(there) + "/" + called(there);
        } catch (IOException | RuntimeException error) {
            Log.w("boite", "a file was not saved", error);
            if (there != null) {
                all.delete(there, null, null);
            }
            return null;
        }
    }
}
