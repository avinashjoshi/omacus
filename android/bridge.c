#include <jni.h>
#include "omacus_mobile.h"

#define JNI(name) Java_com_omacus_notebook_Book_##name

static OmacusBytes borrow(JNIEnv *env, jbyteArray array) {
    jsize len = (*env)->GetArrayLength(env, array);
    if (!len) return (OmacusBytes){0};
    return (OmacusBytes){(uint8_t *)(*env)->GetByteArrayElements(env, array, NULL), len};
}

static void release(JNIEnv *env, jbyteArray array, OmacusBytes bytes) {
    if (bytes.data)
        (*env)->ReleaseByteArrayElements(env, array, (jbyte *)bytes.data, JNI_ABORT);
}

static jbyteArray copy(JNIEnv *env, OmacusReply reply) {
    jbyteArray array = NULL;
    if (reply.status == OMACUS_OK && reply.bytes.len <= INT32_MAX) {
        array = (*env)->NewByteArray(env, reply.bytes.len);
        if (array && reply.bytes.len)
            (*env)->SetByteArrayRegion(env, array, 0, reply.bytes.len, (const jbyte *)reply.bytes.data);
    }
    omacus_free_reply(reply);
    return array;
}

JNIEXPORT jlong JNICALL JNI(open)(JNIEnv *env, jclass cls, jbyteArray saved) {
    OmacusBook *book = NULL;
    if (!saved) return omacus_new(&book) == OMACUS_OK ? (jlong)book : 0;
    OmacusBytes bytes = borrow(env, saved);
    int status = omacus_load(bytes, &book);
    release(env, saved, bytes);
    return status == OMACUS_OK ? (jlong)book : 0;
}

JNIEXPORT void JNICALL JNI(close)(JNIEnv *env, jclass cls, jlong book) {
    omacus_close((OmacusBook *)book);
}

JNIEXPORT jboolean JNICALL JNI(write)(JNIEnv *env, jclass cls, jlong book, jbyteArray id, jbyteArray text) {
    OmacusBytes page = borrow(env, id);
    if (!page.data) return JNI_FALSE;
    int status;
    if (text) {
        OmacusBytes body = borrow(env, text);
        status = omacus_edit((OmacusBook *)book, page, body);
        release(env, text, body);
    } else {
        status = omacus_add((OmacusBook *)book, page);
    }
    release(env, id, page);
    return status == OMACUS_OK;
}

JNIEXPORT jbyteArray JNICALL JNI(snapshot)(JNIEnv *env, jclass cls, jlong book) {
    return copy(env, omacus_snapshot((OmacusBook *)book));
}

JNIEXPORT jbyteArray JNICALL JNI(save)(JNIEnv *env, jclass cls, jlong book) {
    return copy(env, omacus_save((OmacusBook *)book));
}

JNIEXPORT jbyteArray JNICALL JNI(answers)(JNIEnv *env, jclass cls, jlong book, jbyteArray id, jlong revision) {
    OmacusBytes page = borrow(env, id);
    OmacusReply reply = omacus_answers((OmacusBook *)book, page, revision);
    release(env, id, page);
    return copy(env, reply);
}
