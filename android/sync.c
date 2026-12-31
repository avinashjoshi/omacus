#include "bridge.h"

#define JNI(name) Java_com_omacus_notebook_ForegroundSync_##name

typedef struct {
    JNIEnv *env;
    jobject relay;
    jbyteArray result;
    OmacusBytes response;
} Call;

static void clear(Call *call) {
    JNIEnv *env = call->env;
    release(env, call->result, call->response);
    (*env)->DeleteLocalRef(env, call->result);
    call->result = NULL;
    call->response = (OmacusBytes){0};
}

static uint16_t send(void *context, OmacusBytes method, OmacusBytes path, OmacusBytes headers,
                     OmacusBytes body, OmacusBytes *response) {
    Call *call = context;
    JNIEnv *env = call->env;
    clear(call);
    if (body.len > 8 * 1024 * 1024 || (*env)->PushLocalFrame(env, 8) < 0) return 0;
    jclass cls = (*env)->GetObjectClass(env, call->relay);
    jmethodID transmit = (*env)->GetMethodID(env, cls, "send", "([B[B[B[B)[B");
    jbyteArray verb = bytes(env, method), route = bytes(env, path);
    jbyteArray fields = bytes(env, headers), data = bytes(env, body);
    jobject result = NULL;
    if (transmit && verb && route && fields && data && !(*env)->ExceptionCheck(env))
        result = (*env)->CallObjectMethod(env, call->relay, transmit, verb, route, fields, data);
    call->result = (*env)->PopLocalFrame(env, result);
    if (!call->result || (*env)->ExceptionCheck(env)) return 0;
    call->response = borrow(env, call->result);
    const uint8_t *p = call->response.data;
    if (!p || call->response.len < 2) return 0;
    *response = (OmacusBytes){p + 2, call->response.len - 2};
    return ((uint16_t)p[0] << 8) | p[1];
}

static void check(JNIEnv *env, jclass cls, int status) {
    if (status == OMACUS_OK || (*env)->ExceptionCheck(env)) return;
    jmethodID method = (*env)->GetStaticMethodID(env, cls, "check", "(I)V");
    if (method) (*env)->CallStaticVoidMethod(env, cls, method, status);
}

JNIEXPORT jlong JNICALL JNI(pair)(JNIEnv *env, jclass cls, jobject relay, jbyteArray code, jbyteArray name) {
    Call call = {env, relay};
    OmacusPairing *pair = NULL;
    OmacusBytes invite = borrow(env, code), device = borrow(env, name);
    int status = omacus_pair((OmacusRelay){&call, send}, invite, device, &pair);
    release(env, code, invite);
    release(env, name, device);
    clear(&call);
    check(env, cls, status);
    return (jlong)pair;
}

JNIEXPORT jbyteArray JNICALL JNI(match)(JNIEnv *env, jclass cls, jlong pair) {
    return copy(env, omacus_pair_match((OmacusPairing *)pair));
}

JNIEXPORT jint JNICALL JNI(poll)(JNIEnv *env, jclass cls, jlong pair, jobject relay) {
    Call call = {env, relay};
    int status = omacus_pair_poll((OmacusPairing *)pair, (OmacusRelay){&call, send});
    clear(&call);
    return status;
}

JNIEXPORT jlong JNICALL JNI(join)(JNIEnv *env, jclass cls, jlong pair, jobject relay,
                                 jbyteArray numbers, jbyteArray words, jbyteArray offline, jbyteArray selected) {
    Call call = {env, relay};
    OmacusSession *session = NULL;
    OmacusBytes digits = borrow(env, numbers), phrase = borrow(env, words);
    OmacusBytes document = borrow(env, offline), ids = borrow(env, selected);
    int status = omacus_pair_confirm((OmacusPairing *)pair, (OmacusRelay){&call, send},
                                     digits, phrase, document, ids, &session);
    release(env, numbers, digits);
    release(env, words, phrase);
    release(env, offline, document);
    release(env, selected, ids);
    clear(&call);
    check(env, cls, status);
    return (jlong)session;
}

JNIEXPORT void JNICALL JNI(dropPair)(JNIEnv *env, jclass cls, jlong pair) {
    omacus_pair_close((OmacusPairing *)pair);
}

JNIEXPORT jlong JNICALL JNI(restore)(JNIEnv *env, jclass cls, jbyteArray saved) {
    OmacusSession *session = NULL;
    OmacusBytes checkpoint = borrow(env, saved);
    int status = omacus_sync_open(checkpoint, &session);
    release(env, saved, checkpoint);
    check(env, cls, status);
    return (jlong)session;
}

JNIEXPORT jbyteArray JNICALL JNI(checkpoint)(JNIEnv *env, jclass cls, jlong session) {
    return copy(env, omacus_sync_checkpoint((OmacusSession *)session));
}

JNIEXPORT jbyteArray JNICALL JNI(snapshot)(JNIEnv *env, jclass cls, jlong session) {
    return copy(env, omacus_sync_snapshot((OmacusSession *)session));
}

JNIEXPORT jint JNICALL JNI(edit)(JNIEnv *env, jclass cls, jlong session, jbyteArray id, jbyteArray text) {
    OmacusBytes page = borrow(env, id), body = borrow(env, text);
    int status = omacus_sync_edit((OmacusSession *)session, page, body);
    release(env, id, page);
    release(env, text, body);
    return status;
}

JNIEXPORT jint JNICALL JNI(sync)(JNIEnv *env, jclass cls, jlong session, jobject relay) {
    Call call = {env, relay};
    int status = omacus_sync_exchange((OmacusSession *)session, (OmacusRelay){&call, send});
    clear(&call);
    return status;
}

JNIEXPORT void JNICALL JNI(close)(JNIEnv *env, jclass cls, jlong session) {
    omacus_sync_close((OmacusSession *)session);
}
