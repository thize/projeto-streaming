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
JNIEXPORT void JNICALL Java_local_stream_Worker_input(JNIEnv *env, jobject obj, jlong handle, jint x, jint y, jint buttons, jint keys, jboolean absolute) {
    stream_input((Session *)handle,x,y,buttons,keys,absolute);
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
