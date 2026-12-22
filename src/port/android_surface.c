// B3: aurora 51797212 moved its surface-ready JNI entry to its own AuroraSurface class
// (Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady). Our SDL Java shim (SDLSurface.java)
// still declares auroraNativeSetSurfaceReady on org.libsdl.app.SDLSurface; without this forwarder its first
// call in surfaceCreated throws UnsatisfiedLinkError and the app closes at launch.
#ifdef __ANDROID__
#include <jni.h>

JNIEXPORT void JNICALL Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady(JNIEnv* env, jclass cls,
                                                                                     jboolean ready);

JNIEXPORT void JNICALL Java_org_libsdl_app_SDLSurface_auroraNativeSetSurfaceReady(JNIEnv* env, jclass cls,
                                                                                  jboolean ready) {
  Java_dev_encounter_aurora_AuroraSurface_nativeSetSurfaceReady(env, cls, ready);
}
#endif
