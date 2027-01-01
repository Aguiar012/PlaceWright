package dev.placewright.player;

import android.os.Process;
import com.google.androidgamesdk.GameActivity;

/** The game's only screen. It loads the player's library, which does the rest. */
public final class PlayerActivity extends GameActivity {
    // In crates/player/src/machine/life.rs. Each is said before the event itself goes to the
    // game's thread, which that wakes.
    private static native void sayHere();

    private static native void sayAway();

    private static native void sayOver();

    private static native void waitUntilSaved();

    @Override
    protected void onStart() {
        sayHere();
        super.onStart();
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
        sayOver();
        super.onDestroy();
        Process.killProcess(Process.myPid());
    }
}
