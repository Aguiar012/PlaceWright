package dev.placewright.player;

import android.app.Activity;
import android.content.Context;
import android.hardware.input.InputManager;
import android.os.Build;
import android.os.CombinedVibration;
import android.os.Vibrator;
import android.os.VibrationEffect;
import android.os.VibratorManager;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;

/**
 * The gamepads that are plugged in or come by radio. What each says goes to
 * crates/player/src/machine/gamepads, which makes the engine's input of it. Used on the
 * system's own thread alone.
 */
final class Gamepads implements InputManager.InputDeviceListener {
    private static native void here(
            int device, int vendor, String name, boolean rumble, boolean triggers);

    private static native void gone(int device);

    private static native void pressed(int device, int key, boolean down);

    private static native void moved(
            int device,
            float leftX,
            float leftY,
            float rightX,
            float rightY,
            float leftTrigger,
            float rightTrigger,
            float across,
            float down);

    private static native void rest();

    /** One turn of the motors, in milliseconds. They take turns until they are told to stop. */
    private static final long TURN = 4000;

    private final InputManager input;
    private final Set<Integer> devices = new HashSet<>();

    /** How hard the two motors of each that rumbles are to run, of 255. */
    private final Map<Integer, int[]> motors = new HashMap<>();

    private boolean paused;

    Gamepads(Activity activity) {
        input = (InputManager) activity.getSystemService(Context.INPUT_SERVICE);
        input.registerInputDeviceListener(this, null);
        for (int device : input.getInputDeviceIds()) {
            onInputDeviceAdded(device);
        }
    }

    void close() {
        input.unregisterInputDeviceListener(this);
    }

    /** A phone's own buttons and sensors may say that they are one, and have no A. */
    private static boolean isOne(InputDevice device) {
        return device != null
                && !device.isVirtual()
                && device.supportsSource(InputDevice.SOURCE_GAMEPAD)
                && device.hasKeys(KeyEvent.KEYCODE_BUTTON_A)[0];
    }

    private static boolean has(InputDevice device, int axis) {
        return device.getMotionRange(axis, InputDevice.SOURCE_JOYSTICK) != null;
    }

    @Override
    public void onInputDeviceAdded(int id) {
        InputDevice device = input.getInputDevice(id);
        if (!isOne(device) || !devices.add(id)) {
            return;
        }
        boolean triggers =
                has(device, MotionEvent.AXIS_LTRIGGER)
                        || has(device, MotionEvent.AXIS_RTRIGGER)
                        || has(device, MotionEvent.AXIS_BRAKE)
                        || has(device, MotionEvent.AXIS_GAS);
        here(id, device.getVendorId(), device.getName(), rumbles(device), triggers);
    }

    @Override
    public void onInputDeviceRemoved(int id) {
        motors.remove(id);
        if (devices.remove(id)) {
            gone(id);
        }
    }

    /** What it can do may be known only a moment after it is there. */
    @Override
    public void onInputDeviceChanged(int id) {
        onInputDeviceAdded(id);
    }

    /** Takes a button. The rest of what a gamepad has as keys is the system's. */
    boolean key(KeyEvent event) {
        int key = event.getKeyCode();
        boolean ours =
                key >= KeyEvent.KEYCODE_DPAD_UP && key <= KeyEvent.KEYCODE_DPAD_RIGHT
                        || key >= KeyEvent.KEYCODE_BUTTON_A && key <= KeyEvent.KEYCODE_BUTTON_SELECT;
        if (!ours || !devices.contains(event.getDeviceId())) {
            return false;
        }
        if (event.getRepeatCount() == 0) {
            pressed(event.getDeviceId(), key, event.getAction() == KeyEvent.ACTION_DOWN);
        }
        return true;
    }

    /** Takes what the sticks, the triggers and the pad of four ways say. */
    boolean motion(MotionEvent event) {
        if (!event.isFromSource(InputDevice.SOURCE_JOYSTICK)
                || !devices.contains(event.getDeviceId())) {
            return false;
        }
        InputDevice device = event.getDevice();
        boolean usual = device == null || has(device, MotionEvent.AXIS_Z);
        moved(
                event.getDeviceId(),
                event.getAxisValue(MotionEvent.AXIS_X),
                event.getAxisValue(MotionEvent.AXIS_Y),
                event.getAxisValue(usual ? MotionEvent.AXIS_Z : MotionEvent.AXIS_RX),
                event.getAxisValue(usual ? MotionEvent.AXIS_RZ : MotionEvent.AXIS_RY),
                Math.max(
                        event.getAxisValue(MotionEvent.AXIS_LTRIGGER),
                        event.getAxisValue(MotionEvent.AXIS_BRAKE)),
                Math.max(
                        event.getAxisValue(MotionEvent.AXIS_RTRIGGER),
                        event.getAxisValue(MotionEvent.AXIS_GAS)),
                event.getAxisValue(MotionEvent.AXIS_HAT_X),
                event.getAxisValue(MotionEvent.AXIS_HAT_Y));
        return true;
    }

    /** Another window has the gamepads from now on, and says nothing of what was held. */
    void unfocused() {
        rest();
    }

    void paused() {
        paused = true;
        for (int id : motors.keySet()) {
            run(id, new int[2]);
        }
    }

    void resumed() {
        paused = false;
        for (Map.Entry<Integer, int[]> each : motors.entrySet()) {
            run(each.getKey(), each.getValue());
        }
    }

    void rumble(int id, int large, int small) {
        int[] asked = {large, small};
        if (large == 0 && small == 0) {
            motors.remove(id);
        } else {
            motors.put(id, asked);
        }
        if (!paused) {
            run(id, asked);
        }
    }

    @SuppressWarnings("deprecation")
    private static boolean rumbles(InputDevice device) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                ? device.getVibratorManager().getVibratorIds().length > 0
                : device.getVibrator().hasVibrator();
    }

    private static VibrationEffect effect(int strength) {
        return VibrationEffect.createWaveform(new long[] {TURN}, new int[] {strength}, 0);
    }

    /** The large motor is the first of two. One that is alone runs as hard as either is to. */
    @SuppressWarnings("deprecation")
    private void run(int id, int[] asked) {
        InputDevice device = input.getInputDevice(id);
        if (device == null) {
            return;
        }
        int most = Math.max(asked[0], asked[1]);
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            Vibrator motor = device.getVibrator();
            motor.cancel();
            if (most > 0) {
                motor.vibrate(effect(most));
            }
            return;
        }
        VibratorManager all = device.getVibratorManager();
        int[] ids = all.getVibratorIds();
        all.cancel();
        if (most == 0 || ids.length == 0) {
            return;
        }
        if (ids.length == 1) {
            all.vibrate(CombinedVibration.createParallel(effect(most)));
            return;
        }
        CombinedVibration.ParallelCombination both = CombinedVibration.startParallel();
        for (int at = 0; at < 2; at++) {
            if (asked[at] > 0) {
                both.addVibrator(ids[at], effect(asked[at]));
            }
        }
        all.vibrate(both.combine());
    }
}
