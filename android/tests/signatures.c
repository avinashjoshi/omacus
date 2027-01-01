#include <jni.h>
#include "fixture.h"

JNIEXPORT jint JNICALL Java_com_omacus_notebook_SignatureTest_check(JNIEnv *env, jclass type) {
    return check_mobile_signatures();
}
