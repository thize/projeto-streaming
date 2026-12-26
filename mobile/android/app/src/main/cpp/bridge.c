#include <jni.h>
#include "Stream.h"

typedef struct {
    JNIEnv *env;
    jobject worker;
    jmethodID callback;
} Worker;

static int32_t emit(void *context, int32_t kind, const uint8_t *p, int32_t len) {
    Worker *w = context;
    JNIEnv *env = w->env;
    if ((*env)->ExceptionCheck(env)) return 0;
    jbyteArray bytes = (*env)->NewByteArray(env, len);
    if (!bytes) return 0;
    (*env)->SetByteArrayRegion(env, bytes, 0, len, (const jbyte *)p);
    jboolean result = (*env)->CallBooleanMethod(env, w->worker, w->callback, kind, bytes);
    (*env)->DeleteLocalRef(env, bytes);
    return result;
}

JNIEXPORT jlong JNICALL Java_local_stream_Worker_create(JNIEnv *env, jobject obj) {
    return (jlong)stream_new();
}
JNIEXPORT void JNICALL Java_local_stream_Worker_runSession(JNIEnv *env, jobject obj, jlong handle, jstring addr, jstring token) {
    Worker w = {env, obj, (*env)->GetMethodID(env, (*env)->GetObjectClass(env, obj), "event", "(I[B)Z")};
    if (!w.callback) return;
    const char *a = (*env)->GetStringUTFChars(env, addr, NULL);
    const char *t = (*env)->GetStringUTFChars(env, token, NULL);
    if (a && t) stream_run((Session *)handle, a, t, &w, emit);
    if (a) (*env)->ReleaseStringUTFChars(env, addr, a);
    if (t) (*env)->ReleaseStringUTFChars(env, token, t);
}
JNIEXPORT void JNICALL Java_local_stream_Worker_profile(JNIEnv *env, jobject obj, jlong handle, jint width, jint height, jint fps, jint kbps) {
    if (!handle || width < 0 || width > 65535 || height < 0 || height > 65535 || fps < 0 || fps > 65535 || kbps < 0) return;
    stream_profile((Session *)handle, (uint16_t)width, (uint16_t)height, (uint16_t)fps, (uint32_t)kbps);
}
JNIEXPORT void JNICALL Java_local_stream_Worker_keyframe(JNIEnv *env, jobject obj, jlong handle) {
    if (handle) stream_keyframe((Session *)handle);
}
JNIEXPORT void JNICALL Java_local_stream_Worker_input(JNIEnv *env, jobject obj, jlong handle, jint x, jint y, jint buttons, jint keys, jboolean absolute) {
    stream_input((Session *)handle,x,y,buttons,keys,absolute);
}
JNIEXPORT jboolean JNICALL Java_local_stream_Worker_gamepad(JNIEnv *env, jobject obj, jlong handle, jint slot, jboolean attached, jint buttons, jint lt, jint rt, jint lx, jint ly, jint rx, jint ry) {
    if (!handle || slot < 0 || slot > 3) return JNI_FALSE;
    if (lt < 0) lt = 0; else if (lt > 255) lt = 255;
    if (rt < 0) rt = 0; else if (rt > 255) rt = 255;
    if (lx < -32768) lx = -32768; else if (lx > 32767) lx = 32767;
    if (ly < -32768) ly = -32768; else if (ly > 32767) ly = 32767;
    if (rx < -32768) rx = -32768; else if (rx > 32767) rx = 32767;
    if (ry < -32768) ry = -32768; else if (ry > 32767) ry = 32767;
    return stream_gamepad((Session *)handle, (uint8_t)slot, attached ? 1 : 0, (uint16_t)(buttons & 0xFFFF),
        (uint8_t)lt, (uint8_t)rt, (int16_t)lx, (int16_t)ly, (int16_t)rx, (int16_t)ry) == 1;
}
JNIEXPORT jboolean JNICALL Java_local_stream_Worker_keyScancode(JNIEnv *env, jobject obj, jlong handle, jint scan, jboolean extended, jboolean pressed) {
    if (!handle || scan <= 0 || scan > 0x7E) return JNI_FALSE;
    return stream_key_scancode((Session *)handle, (uint16_t)scan, extended ? 1 : 0, pressed ? 1 : 0) == 1;
}
JNIEXPORT jboolean JNICALL Java_local_stream_Worker_scroll(JNIEnv *env, jobject obj, jlong handle, jint vertical, jint horizontal) {
    if (!handle) return JNI_FALSE;
    if (vertical < -2400) vertical = -2400; else if (vertical > 2400) vertical = 2400;
    if (horizontal < -2400) horizontal = -2400; else if (horizontal > 2400) horizontal = 2400;
    return stream_scroll((Session *)handle, (int16_t)vertical, (int16_t)horizontal) == 1;
}
JNIEXPORT void JNICALL Java_local_stream_Worker_inputAlive(JNIEnv *env, jobject obj, jlong handle, jboolean focused) {
    if (handle) stream_input_alive((Session *)handle, focused ? 1 : 0);
}
JNIEXPORT jboolean JNICALL Java_local_stream_Worker_cameraVirtual(JNIEnv *env, jobject obj, jlong handle, jbyteArray jpeg) {
    if (!handle || !jpeg) return JNI_FALSE;
    jsize length = (*env)->GetArrayLength(env, jpeg);
    if (length < 4 || length > 65535) return JNI_FALSE;
    jbyte *data = (*env)->GetByteArrayElements(env, jpeg, NULL);
    if (!data) return JNI_FALSE;
    int result = stream_camera_virtual((Session *)handle, (const uint8_t *)data, length);
    (*env)->ReleaseByteArrayElements(env, jpeg, data, JNI_ABORT);
    return result == 1;
}
JNIEXPORT void JNICALL Java_local_stream_Worker_stop(JNIEnv *env, jobject obj, jlong handle) {
    stream_stop((Session *)handle);
}
JNIEXPORT void JNICALL Java_local_stream_Worker_release(JNIEnv *env, jobject obj, jlong handle) {
    stream_free((Session *)handle);
}

JNIEXPORT void JNICALL Java_local_stream_Worker_revokeCapture(JNIEnv *env, jobject obj, jlong handle, jint mask) {
    if (handle && mask >= 1 && mask <= 3) stream_revoke_capture((Session *)handle, (uint8_t)mask);
}

JNIEXPORT void JNICALL Java_local_stream_Worker_voice(JNIEnv *env, jobject obj, jlong handle, jshortArray samples) {
    if ((*env)->GetArrayLength(env,samples) != 240) return;
    int16_t pcm[240];
    (*env)->GetShortArrayRegion(env,samples,0,240,pcm);
    if (!(*env)->ExceptionCheck(env)) stream_voice((Session *)handle,pcm);
}

JNIEXPORT jboolean JNICALL Java_local_stream_Worker_launch(JNIEnv *env, jobject obj, jlong handle, jint index) {
    return index>=0 && index<24 && stream_launch((Session *)handle,(uint8_t)index);
}
JNIEXPORT jboolean JNICALL Java_local_stream_Worker_closeApp(JNIEnv *env, jobject obj, jlong handle, jint index) {
    return index>=0 && index<24 && stream_close_app((Session *)handle,(uint8_t)index);
}
JNIEXPORT jboolean JNICALL Java_local_stream_Worker_shareText(JNIEnv *env, jobject obj, jlong handle, jbyteArray bytes) {
    jsize count = (*env)->GetArrayLength(env,bytes);
    if (count<1 || count>16384) return JNI_FALSE;
    jbyte *data = (*env)->GetByteArrayElements(env,bytes,NULL);
    if (!data) return JNI_FALSE;
    int result = stream_text((Session *)handle,(const uint8_t *)data,count);
    (*env)->ReleaseByteArrayElements(env,bytes,data,JNI_ABORT);
    return result==1;
}
JNIEXPORT void JNICALL Java_local_stream_Worker_preview(JNIEnv *env,jobject obj,jlong handle,jbyteArray pixels) {
    if ((*env)->GetArrayLength(env,pixels)!=57600) return;
    jbyte *data = (*env)->GetByteArrayElements(env,pixels,NULL);
    if (!data) return;
    stream_preview((Session *)handle,(const uint8_t *)data,57600);
    (*env)->ReleaseByteArrayElements(env,pixels,data,JNI_ABORT);
}

JNIEXPORT jboolean JNICALL Java_local_stream_MainActivity_wake(JNIEnv *env,jobject obj,jstring mac) {
    const char *s = (*env)->GetStringUTFChars(env,mac,NULL);
    if (!s) return JNI_FALSE;
    int result = stream_wake(s);
    (*env)->ReleaseStringUTFChars(env,mac,s);
    return result == 1;
}
