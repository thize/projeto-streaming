import ctypes,os,sys
from pathlib import Path
root=Path(__file__).resolve().parents[1]
lib=ctypes.CDLL(str(root/'target'/os.getenv('PROFILE','distribution')/('engine.dll' if os.name=='nt' else 'libengine.dylib')))
u=ctypes.c_uint64
for name,args in [('create',[ctypes.c_uint32]),('start',[u,ctypes.c_uint32]),('current',[u,u]),('cancel',[u]),('destroy',[u])]:
    f=getattr(lib,'stream_'+name)
    f.argtypes=args
    f.restype=u
assert lib.stream_create(8)==0
for _ in range(1000):
    h=lib.stream_create(1)
    assert h!=0
    g=lib.stream_start(h,3)
    assert g and lib.stream_current(h,g)==1
    assert lib.stream_cancel(h)==1
    assert lib.stream_current(h,g)==0
    assert lib.stream_start(h,2)>g
    assert lib.stream_current(h,g)==0
    assert lib.stream_destroy(h)==1
    assert lib.stream_destroy(h)==0
print('OK ABI v1, 1000 cycles, cancellation, invalid version and stale callbacks')

