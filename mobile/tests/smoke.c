#include "omacus_mobile.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BYTES(s) ((OmacusBytes){(const uint8_t *)(s), sizeof(s) - 1})
#define A BYTES("a")
#define B BYTES("b")
#define FIRST "12 × 50\n18 × 24\n"
#define SECOND "// 🧮\0café\nn = 4\nn + 5"

static void expect(OmacusReply reply, const char *json) {
    assert(reply.status == OMACUS_OK);
    assert(reply.bytes.len == strlen(json));
    assert(memcmp(reply.bytes.data, json, reply.bytes.len) == 0);
    omacus_free_reply(reply);
}

static void failed(OmacusReply reply, int32_t status) {
    assert(reply.status == status);
    assert(!reply.bytes.data && !reply.bytes.len);
    omacus_free_reply(reply);
}

static void check(OmacusBook *book) {
    expect(omacus_snapshot(book),
           "{\"pages\":[{\"id\":\"a\",\"text\":\"12 × 50\\n18 × 24\\n\"},"
           "{\"id\":\"b\",\"text\":\"// 🧮\\u0000café\\nn = 4\\nn + 5\"}]}");
    expect(omacus_answers(book, B, 6),
           "{\"id\":\"b\",\"revision\":6,\"lines\":[null,\"4\",\"9\"]}");
    expect(omacus_answers(book, A, 7),
           "{\"id\":\"a\",\"revision\":7,\"lines\":[\"600\",\"432\",null]}");
}

static void write_book(const char *path) {
    OmacusBook *book = NULL;
    assert(omacus_new(&book) == OMACUS_OK && book);
    expect(omacus_snapshot(book), "{\"pages\":[]}");
    assert(omacus_add(book, A) == OMACUS_OK);
    assert(omacus_add(book, B) == OMACUS_OK);
    assert(omacus_edit(book, A, BYTES(FIRST)) == OMACUS_OK);
    assert(omacus_edit(book, B, BYTES(SECOND)) == OMACUS_OK);
    assert(omacus_add(book, A) == OMACUS_DUPLICATE_PAGE);
    assert(omacus_add(book, BYTES("")) == OMACUS_INVALID_INPUT);
    assert(omacus_add(book, BYTES("bad/id")) == OMACUS_INVALID_INPUT);
    assert(omacus_edit(book, A, BYTES("\xff")) == OMACUS_INVALID_INPUT);
    assert(omacus_edit(book, A, (OmacusBytes){NULL, 1}) == OMACUS_INVALID_INPUT);
    assert(omacus_edit(book, BYTES("missing"), BYTES("")) == OMACUS_NO_PAGE);
    failed(omacus_answers(book, BYTES("missing"), 5), OMACUS_NO_PAGE);
    check(book);
    OmacusReply saved = omacus_save(book);
    omacus_close(book);
    assert(saved.status == OMACUS_OK && saved.bytes.len);
    FILE *out = fopen(path, "wb");
    assert(out && fwrite(saved.bytes.data, 1, saved.bytes.len, out) == saved.bytes.len);
    assert(fclose(out) == 0);
    omacus_free_reply(saved);
}

static void read_book(const char *path) {
    FILE *in = fopen(path, "rb");
    assert(in && fseek(in, 0, SEEK_END) == 0);
    long size = ftell(in);
    assert(size > 1);
    rewind(in);
    uint8_t *data = malloc(size);
    assert(data && fread(data, 1, size, in) == (size_t)size);
    assert(fclose(in) == 0);
    OmacusBook *book = NULL;
    assert(omacus_load((OmacusBytes){data, size - 1}, &book) == OMACUS_INVALID_BOOK && !book);
    assert(omacus_load((OmacusBytes){data, size}, &book) == OMACUS_OK && book);
    free(data);
    check(book);
    assert(omacus_edit(book, A, BYTES("12 × 50\n1 / 0")) == OMACUS_OK);
    expect(omacus_answers(book, A, UINT64_MAX),
           "{\"id\":\"a\",\"revision\":18446744073709551615,\"lines\":[\"600\",null]}");
    assert(omacus_edit(book, A, (OmacusBytes){NULL, 0}) == OMACUS_OK);
    expect(omacus_answers(book, A, 9), "{\"id\":\"a\",\"revision\":9,\"lines\":[null]}");
    omacus_close(book);
}

int main(int argc, char **argv) {
    assert(argc == 3);
    OmacusPairing *pair = NULL;
    OmacusSession *session = NULL;
    OmacusRelay relay = {0};
    assert(omacus_pair(relay, BYTES("bad"), BYTES("phone"), &pair) == OMACUS_INVALID_INPUT && !pair);
    assert(omacus_sync_open(BYTES("bad"), &session) == OMACUS_INVALID_INPUT && !session);
    failed(omacus_pair_match(NULL), OMACUS_INVALID_INPUT);
    failed(omacus_sync_checkpoint(NULL), OMACUS_INVALID_INPUT);
    failed(omacus_sync_snapshot(NULL), OMACUS_INVALID_INPUT);
    assert(omacus_sync_exchange(NULL, relay) == OMACUS_INVALID_INPUT);
    omacus_pair_close(NULL);
    omacus_sync_close(NULL);
    assert(omacus_new(NULL) == OMACUS_INVALID_INPUT);
    omacus_close(NULL);
    failed(omacus_save(NULL), OMACUS_INVALID_INPUT);
    OmacusBook *book = NULL;
    assert(omacus_load(BYTES(""), &book) == OMACUS_INVALID_BOOK && !book);
    assert(omacus_load(BYTES("bad"), &book) == OMACUS_INVALID_BOOK && !book);
    if (strcmp(argv[1], "write") == 0) {
        write_book(argv[2]);
    } else {
        assert(strcmp(argv[1], "read") == 0);
        read_book(argv[2]);
    }
    printf("%s: page a, revision 7, lines 600 / 432 / no answer; page b intact\n", argv[1]);
}
