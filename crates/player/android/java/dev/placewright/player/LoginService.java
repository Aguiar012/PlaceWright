package dev.placewright.player;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.util.Log;

/**
 * Keeps the app running while the player logs in on a page in the browser over it, as the page
 * sends its answer to the app. Without it the system freezes the app in about a minute, and the
 * answer is lost. It is there for that alone, and the system ends it after three minutes.
 */
public final class LoginService extends Service {
    private static final String CHANNEL = "login";
    private static final int NOTICE = 1;

    /** Called while the app is before the player, as no service may begin later. */
    static void start(Context context) {
        try {
            context.startService(new Intent(context, LoginService.class));
        } catch (IllegalStateException error) {
            Log.w("placewright", "the app may be frozen as the player logs in", error);
        }
    }

    static void stop(Context context) {
        context.stopService(new Intent(context, LoginService.class));
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startForeground(
                        NOTICE, notice(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE);
            } else {
                startForeground(NOTICE, notice());
            }
        } catch (IllegalStateException error) {
            Log.w("placewright", "the app may be frozen as the player logs in", error);
            stopSelf();
        }
        return START_NOT_STICKY;
    }

    /** What the system wants shown meanwhile. From Android 13 on it is only among active apps. */
    private Notification notice() {
        String words = "Waiting for you to log in";
        NotificationChannel channel =
                new NotificationChannel(CHANNEL, "Login", NotificationManager.IMPORTANCE_LOW);
        getSystemService(NotificationManager.class).createNotificationChannel(channel);
        Intent back =
                new Intent(this, PlayerActivity.class)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(getApplicationInfo().icon)
                .setContentTitle(words)
                .setContentIntent(
                        PendingIntent.getActivity(this, 0, back, PendingIntent.FLAG_IMMUTABLE))
                .build();
    }

    /** The system's word that the time is over, on Android 14; not to stop then is a fault. */
    @Override
    public void onTimeout(int id) {
        stopSelf();
    }

    /** The same from Android 15 on. */
    @Override
    public void onTimeout(int id, int type) {
        stopSelf();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
