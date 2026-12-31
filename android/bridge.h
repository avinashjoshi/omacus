#include <jni.h>
#include "omacus_mobile.h"

static OmacusBytes borrow(JNIEnv *env, jbyteArray array) {
    if ((*env)->ExceptionCheck(env)) return (OmacusBytes){0};
    jsize len = (*env)->GetArrayLength(env, array);
    if (!len) return (OmacusBytes){0};
    return (OmacusBytes){(uint8_t *)(*env)->GetByteArrayElements(env, array, NULL), len};
}

static void release(JNIEnv *env, jbyteArray array, OmacusBytes bytes) {
    if (bytes.data)
        (*env)->ReleaseByteArrayElements(env, array, (jbyte *)bytes.data, JNI_ABORT);
}

static jbyteArray bytes(JNIEnv *env, OmacusBytes input) {
    if (input.len > INT32_MAX || (*env)->ExceptionCheck(env)) return NULL;
    jbyteArray array = (*env)->NewByteArray(env, input.len);
    if (array && input.len)
        (*env)->SetByteArrayRegion(env, array, 0, input.len, (const jbyte *)input.data);
    return array;
}

static jbyteArray copy(JNIEnv *env, OmacusReply reply) {
    jbyteArray array = reply.status == OMACUS_OK ? bytes(env, reply.bytes) : NULL;
    omacus_free_reply(reply);
    return array;
}
