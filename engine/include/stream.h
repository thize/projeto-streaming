#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
/* ABI v1. Zero signals failure. Never interpret handles as addresses. */
uint64_t stream_create(uint32_t version);
uint64_t stream_start(uint64_t handle, uint32_t resources);
uint64_t stream_current(uint64_t handle, uint64_t generation);
uint64_t stream_cancel(uint64_t handle);
uint64_t stream_destroy(uint64_t handle);
#ifdef __cplusplus
}
#endif

