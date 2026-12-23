#undef NDEBUG
#include "decode_retry.h"
#include <cassert>
#include <cstdio>

int main() {
    const uint8_t idr264[] = {0, 0, 0, 1, 0x65, 0x88};
    const uint8_t delta264[] = {0, 0, 1, 0x41, 0x9a};
    const uint8_t idrHevc[] = {0, 0, 0, 1, 0x26, 0x01};
    const uint8_t deltaHevc[] = {0, 0, 0, 1, 0x02, 0x01};
    const uint8_t keyAv1[] = {0x12, 0x00, 0x0a, 0x01, 0x00};
    const uint8_t deltaAv1[] = {0x12, 0x00, 0x32, 0x01, 0x00};
    assert(isKeyframeUnit(1, idr264, sizeof(idr264)));
    assert(!isKeyframeUnit(1, delta264, sizeof(delta264)));
    assert(isKeyframeUnit(2, idrHevc, sizeof(idrHevc)));
    assert(!isKeyframeUnit(2, deltaHevc, sizeof(deltaHevc)));
    assert(isKeyframeUnit(3, keyAv1, sizeof(keyAv1)));
    assert(!isKeyframeUnit(3, deltaAv1, sizeof(deltaAv1)));

    HwRetry fresh;
    fresh.submit(false);
    assert(!fresh.error());
    fresh.submit(true);
    assert(fresh.error());

    HwRetry proven;
    proven.picture();
    for (int i = 0; i < 40; ++i) {
        proven.submit(false);
        assert(!proven.error());
    }
    for (int i = 0; i < 2; ++i) {
        proven.submit(true);
        assert(!proven.error());
    }
    proven.picture();
    for (int i = 0; i < 2; ++i) {
        proven.submit(true);
        assert(!proven.error());
    }
    proven.submit(true);
    assert(proven.error());
    puts("PASS decode_retry_test");
}
