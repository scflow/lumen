"""One-shot SSH action, never part of the periodic telemetry probe."""
import ctypes as c
import json
import uuid


def read_memory(cuda, device):
    context = c.c_void_p()
    release = getattr(cuda, "cuDevicePrimaryCtxRelease_v2", None) or cuda.cuDevicePrimaryCtxRelease
    if cuda.cuDevicePrimaryCtxRetain(c.byref(context), device):
        return None
    try:
        if cuda.cuCtxSetCurrent(context):
            return None
        free, total = c.c_size_t(), c.c_size_t()
        if cuda.cuMemGetInfo_v2(c.byref(free), c.byref(total)):
            return None
        return dict(free_bytes=free.value, total_bytes=total.value)
    finally:
        cuda.cuCtxSetCurrent(None)
        release(device)


def sample(cuda):
    count = c.c_int()
    if cuda.cuInit(0) or cuda.cuDeviceGetCount(c.byref(count)):
        return {}
    get_uuid = getattr(cuda, "cuDeviceGetUuid_v2", None) or cuda.cuDeviceGetUuid
    readings = {}
    for index in range(count.value):
        device = c.c_int()
        raw = c.create_string_buffer(16)
        if cuda.cuDeviceGet(c.byref(device), index) or get_uuid(raw, device):
            continue
        memory = read_memory(cuda, device)
        if memory:
            # CUDA_VISIBLE_DEVICES may restrict or reorder the devices.
            readings["GPU-" + str(uuid.UUID(bytes=raw.raw))] = memory
    return readings


if __name__ == "__main__":
    print(json.dumps(sample(c.CDLL("libcuda.so.1"))))
