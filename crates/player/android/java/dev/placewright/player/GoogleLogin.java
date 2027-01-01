package dev.placewright.player;

import android.app.Activity;
import android.content.MutableContextWrapper;
import android.os.CancellationSignal;
import android.os.Handler;
import android.os.Looper;
import androidx.credentials.ClearCredentialStateRequest;
import androidx.credentials.Credential;
import androidx.credentials.CredentialManager;
import androidx.credentials.CredentialManagerCallback;
import androidx.credentials.CustomCredential;
import androidx.credentials.GetCredentialRequest;
import androidx.credentials.GetCredentialResponse;
import androidx.credentials.exceptions.ClearCredentialException;
import androidx.credentials.exceptions.GetCredentialException;
import com.google.android.gms.common.ConnectionResult;
import com.google.android.gms.common.GoogleApiAvailability;
import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption;
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential;

/**
 * Google's own picker of an account, by Android's Credential Manager. What the player picks is
 * told to crates/player/src/machine/google.rs as an ID token, and a failure as the kind of it.
 * Neither is ever logged here.
 */
public final class GoogleLogin {
    /** An answer to the ask of this number: a token, or what went wrong and its words. */
    private static native void answer(int ask, String token, String wrong, String words);

    /** What is wrong where the device has no Google services that could show the picker. */
    private static final String NO_SERVICES = "no-services";

    /** The picker that is open. The system's own thread alone uses it. */
    private static CancellationSignal open;

    private GoogleLogin() {}

    private static void onMain(Runnable does) {
        new Handler(Looper.getMainLooper()).post(does);
    }

    /** Opens the picker. The game's thread calls it. */
    public static void ask(Activity activity, int ask, String client, String nonce) {
        onMain(
                () -> {
                    try {
                        show(activity, ask, client, nonce);
                    } catch (RuntimeException error) {
                        answer(ask, null, error.getClass().getName(), null);
                    }
                });
    }

    private static void show(Activity activity, int ask, String client, String nonce) {
        close();
        CancellationSignal signal = new CancellationSignal();
        open = signal;
        GetCredentialRequest request =
                new GetCredentialRequest.Builder()
                        .addCredentialOption(
                                new GetSignInWithGoogleOption.Builder(client)
                                        .setNonce(nonce)
                                        .build())
                        .build();
        CredentialManager.create(activity)
                .getCredentialAsync(
                        // As Google advises, so that a picker left open holds no activity.
                        new MutableContextWrapper(activity),
                        request,
                        signal,
                        activity.getMainExecutor(),
                        new CredentialManagerCallback<
                                GetCredentialResponse, GetCredentialException>() {
                            @Override
                            public void onResult(GetCredentialResponse response) {
                                answer(ask, token(response.getCredential()), null, null);
                            }

                            @Override
                            public void onError(GetCredentialException error) {
                                CharSequence words = error.getErrorMessage();
                                answer(
                                        ask,
                                        null,
                                        hasServices(activity) ? error.getType() : NO_SERVICES,
                                        words == null ? null : words.toString());
                            }
                        });
    }

    /** The ID token of what was picked; null for anything that has none. */
    private static String token(Credential picked) {
        if (!(picked instanceof CustomCredential)) {
            return null;
        }
        switch (picked.getType()) {
            case GoogleIdTokenCredential.TYPE_GOOGLE_ID_TOKEN_CREDENTIAL:
            case GoogleIdTokenCredential.TYPE_GOOGLE_ID_TOKEN_SIWG_CREDENTIAL:
                return GoogleIdTokenCredential.createFrom(picked.getData()).getIdToken();
            default:
                return null;
        }
    }

    private static boolean hasServices(Activity activity) {
        try {
            return GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(activity)
                    == ConnectionResult.SUCCESS;
        } catch (RuntimeException error) {
            return false;
        }
    }

    private static void close() {
        if (open != null) {
            open.cancel();
            open = null;
        }
    }

    /** Closes the picker, if it is open. The game's thread calls it. */
    public static void stop() {
        onMain(GoogleLogin::close);
    }

    /** Has the system forget who was picked, as the player logs off. The game's thread calls it. */
    public static void forget(Activity activity) {
        onMain(
                () -> {
                    try {
                        CredentialManager.create(activity)
                                .clearCredentialStateAsync(
                                        new ClearCredentialStateRequest(),
                                        null,
                                        activity.getMainExecutor(),
                                        new CredentialManagerCallback<
                                                Void, ClearCredentialException>() {
                                            @Override
                                            public void onResult(Void nothing) {}

                                            // The picker asks who it is anyway.
                                            @Override
                                            public void onError(ClearCredentialException error) {}
                                        });
                    } catch (RuntimeException error) {
                        // As above: a device that has no Google services has nothing to forget.
                    }
                });
    }
}
