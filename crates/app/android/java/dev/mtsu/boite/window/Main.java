package dev.mtsu.boite.window;

import android.Manifest;
import android.app.Activity;
import android.app.DownloadManager;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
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
import android.util.Log;
import android.view.Display;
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
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.URLConnection;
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
    private static final int NOTICES = 2;
    /** More than an agent is ever sent. */
    private static final int LARGEST = 64 << 20;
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

    /** Somebody reads the screen, from this view, or nobody does any more. */
    private static native void heard(View all);

    /** Where the reader of the screen is in that view, or a place without a size when it is nowhere. */
    private static native void rests(int left, int top, int right, int bottom);

    private static native void files(String[] names, byte[][] all);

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
        if (!old && given.hasExtra(Notices.THREAD)) {
            leads(given.getStringExtra(Notices.THREAD), given.getStringExtra(Notices.CORE), given.getIdentifier());
        }
    }

    @Override
    protected void onNewIntent(Intent given) {
        super.onNewIntent(given);
        leads(given);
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
                files(new String[0], new byte[0][]);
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
        // One that is far takes its time.
        new Thread(() -> {
            String[] names = new String[all.size()];
            byte[][] files = new byte[all.size()][];
            for (int at = 0; at < names.length; at++) {
                names[at] = called(all.get(at));
                files[at] = read(all.get(at));
            }
            files(names, files);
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

    /** Nothing of one that cannot be read, or that is too large. */
    private byte[] read(Uri file) {
        try (InputStream from = getContentResolver().openInputStream(file)) {
            ByteArrayOutputStream all = new ByteArrayOutputStream();
            byte[] part = new byte[1 << 16];
            for (int had = from.read(part); had >= 0; had = from.read(part)) {
                all.write(part, 0, had);
                if (all.size() > LARGEST) {
                    return null;
                }
            }
            return all.toByteArray();
        } catch (Exception | OutOfMemoryError none) {
            return null;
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

    /** Opens what was saved with this number, or shows the downloads where it is. */
    void views(long number, int shows) {
        Uri there = saved(number);
        Intent all = new Intent(DownloadManager.ACTION_VIEW_DOWNLOADS);
        Intent one = new Intent(Intent.ACTION_VIEW, there).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        runOnUiThread(() -> {
            for (Intent asks : shows == 1 ? List.of(all) : List.of(one, all)) {
                try {
                    startActivity(asks);
                    return;
                } catch (RuntimeException none) {
                    Log.w("boite", "nothing opens such a file");
                }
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
