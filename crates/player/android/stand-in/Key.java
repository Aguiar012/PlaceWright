import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.util.Base64;

/**
 * Makes the key the stand-in for Google's billing library signs with, in a file, and prints the
 * licence key that goes with it: {@code java Key.java <file>}.
 */
final class Key {
    public static void main(String[] given) throws Exception {
        KeyPairGenerator makes = KeyPairGenerator.getInstance("RSA");
        makes.initialize(2048);
        KeyPair pair = makes.generateKeyPair();
        Base64.Encoder text = Base64.getEncoder();
        Files.writeString(Path.of(given[0]), text.encodeToString(pair.getPrivate().getEncoded()));
        System.out.println(text.encodeToString(pair.getPublic().getEncoded()));
    }
}
