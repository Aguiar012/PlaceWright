// A native library for the proof: it is loaded only if it lies right in the APK.
#include <jni.h>
#include <unistd.h>

JNIEXPORT jint JNICALL Java_dev_placewright_proof_Main_page(JNIEnv *env, jclass class) {
    (void)env;
    (void)class;
    return (jint)sysconf(_SC_PAGESIZE);
}
