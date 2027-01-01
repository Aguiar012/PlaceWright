package dev.placewright.player;

import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.window.OnBackInvokedDispatcher;
import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.TypingView;

/** The game's only screen. It loads the player's library, which does the rest. */
public final class PlayerActivity extends GameActivity {
    // In crates/player/src/machine/life.rs. Each is said before the event itself goes to the
    // game's thread, which that wakes.
    private static native void sayHere();

    private static native void sayAway();

    private static native void sayOver();

    private static native void waitUntilSaved();

    // In crates/player/src/machine/hand.rs.
    private static native void pressBack();

    private static native void pressReturn();

    private final Billing billing = new Billing(this);
    private Gamepads gamepads;
    private EditMenu editMenu;

    /** What the game sells by on this device. The game's thread calls it. */
    Billing billing() {
        return billing;
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        gamepads = new Gamepads(this);
        editMenu = new EditMenu(this, mSurfaceView);
        // The picture is drawn beside and under a camera in the screen as well.
        WindowManager.LayoutParams window = getWindow().getAttributes();
        window.layoutInDisplayCutoutMode =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                        ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                        : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        getWindow().setAttributes(window);
        hideBars();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(
                            OnBackInvokedDispatcher.PRIORITY_DEFAULT, () -> pressBack());
        }
    }

    /**
     * Hides the system's bars. A swipe from an edge shows them for a moment. The system is asked
     * itself: AndroidX's class for this needs a library that is not in the app.
     */
    @SuppressWarnings("deprecation")
    private void hideBars() {
        View view = getWindow().getDecorView();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsetsController bars = view.getWindowInsetsController();
            if (bars != null) {
                bars.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                bars.hide(WindowInsets.Type.systemBars());
            }
            return;
        }
        view.setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                        | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
    }

    /** What was over the game, such as a question of the system's, may have brought them back. */
    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) {
            hideBars();
        } else {
            gamepads.unfocused();
        }
    }

    /** Runs the motors of a gamepad this hard, of 255. The game's thread calls it. */
    public void rumble(int device, int large, int small) {
        runOnUiThread(() -> gamepads.rumble(device, large, small));
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent event) {
        return gamepads.motion(event) || super.dispatchGenericMotionEvent(event);
    }

    /** A gamepad's buttons, and Back, where it is still told as a key: before Android 13. */
    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (gamepads.key(event)) {
            return true;
        }
        if (event.getKeyCode() != KeyEvent.KEYCODE_BACK
                || Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return super.dispatchKeyEvent(event);
        }
        if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) {
            pressBack();
        }
        return true;
    }

    /** The return key of the keyboard on the screen, in a box of one line. */
    @Override
    public void onEditorAction(int action) {
        pressReturn();
    }

    /** What the keyboard is given to type with, which has its own menu for the text. */
    @Override
    protected InputEnabledSurfaceView createSurfaceView() {
        return new TypingView(this, EditMenu::ask);
    }

    /** Shows the system's menu for the box that is typed in. The game's thread calls it. */
    public void showEditMenu(
            int left,
            int top,
            int right,
            int bottom,
            boolean all,
            boolean cut,
            boolean copy,
            boolean paste) {
        Rect caret = new Rect(left, top, right, bottom);
        runOnUiThread(() -> editMenu.show(caret, all, cut, copy, paste));
    }

    public void hideEditMenu() {
        runOnUiThread(() -> editMenu.hide());
    }

    /** Puts text on the clipboard. The game's thread calls it, as it does the next. */
    public void copy(String text, boolean secret) {
        editMenu.copy(text, secret);
    }

    /** The text on the clipboard, which the player asked to have put in. */
    public String pasted() {
        return editMenu.pasted();
    }

    /**
     * Opens a page in the player's browser, and says whether there is one. The game's thread
     * calls it, as it does the next.
     */
    public boolean openPage(String address) {
        return Pages.open(this, address);
    }

    /** Whether the app is to run on while a page is over it. */
    public void stayAwake(boolean awake) {
        if (awake) {
            LoginService.start(this);
        } else {
            LoginService.stop(this);
        }
    }

    /** Has the game in front of the browser again. */
    public void comeBack() {
        runOnUiThread(() -> Pages.comeBack(this));
    }

    /** Whether the phone has an emoji. The game's thread calls it, as it does the next. */
    public boolean hasEmoji(String emoji) {
        return Emoji.has(emoji);
    }

    public int[] drawEmoji(String emoji, int side) {
        return Emoji.draw(emoji, side);
    }

    /** Has the screen held this way, one of `ActivityInfo`'s. The game's thread calls it. */
    public void turn(int way) {
        runOnUiThread(() -> setRequestedOrientation(way));
    }

    @Override
    protected void onStart() {
        sayHere();
        super.onStart();
    }

    @Override
    protected void onResume() {
        super.onResume();
        billing.resumed();
        gamepads.resumed();
    }

    @Override
    protected void onPause() {
        billing.paused();
        gamepads.paused();
        super.onPause();
    }

    /**
     * The player has left the app, which the system may end from now on with no word. So this
     * returns once the game has saved.
     */
    @Override
    protected void onStop() {
        sayAway();
        super.onStop();
        waitUntilSaved();
    }

    /**
     * Closes the game, as closing its window does on a computer, and waits for that. Then it
     * ends the process: the library can be started once in each.
     */
    @Override
    protected void onDestroy() {
        gamepads.close();
        sayOver();
        super.onDestroy();
        Process.killProcess(Process.myPid());
    }
}
