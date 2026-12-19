"""PDH counters for this test's processes only. Percent busy does not count copies."""
import ctypes as c
from ctypes import wintypes as w
import re

pdh=c.WinDLL('pdh')

class Value(c.Structure):
    _fields_=[('status',w.DWORD),('number',c.c_double)]

class Item(c.Structure):
    _fields_=[('name',w.LPWSTR),('value',Value)]

class Engines:
    def __init__(self):
        self.query=w.HANDLE()
        assert pdh.PdhOpenQueryW(None,0,c.byref(self.query))==0
        self.counters={}
        for key,path in [('vram',r'\GPU Process Memory(*)\Dedicated Usage'),
                         ('engine',r'\GPU Engine(*)\Utilization Percentage')]:
            counter=w.HANDLE()
            rc=pdh.PdhAddEnglishCounterW(self.query,path,0,c.byref(counter))
            if rc: raise OSError(hex(rc & 0xffffffff),path)
            self.counters[key]=counter
        pdh.PdhCollectQueryData(self.query)
    def read(self,pids):
        assert pdh.PdhCollectQueryData(self.query)==0
        result={}
        for key,counter in self.counters.items():
            size,count=w.DWORD(),w.DWORD()
            args=(counter,0x200,c.byref(size),c.byref(count))
            pdh.PdhGetFormattedCounterArrayW(*args,None)
            if not size.value: continue
            buf=c.create_string_buffer(size.value)
            if pdh.PdhGetFormattedCounterArrayW(*args,buf): continue
            items=c.cast(buf,c.POINTER(Item))
            for i in range(count.value):
                item=items[i]
                m=re.match(r'pid_(\d+)_',item.name)
                if not m or item.value.status>1 or int(m[1]) not in pids: continue
                label=pids[int(m[1])]+'_'+('MiB' if key=='vram' else item.name.split('engtype_')[-1].split('#')[0])
                result[label]=round(result.get(label,0)+item.value.number/(2**20 if key=='vram' else 1),5)
        return result
    def close(self):
        pdh.PdhCloseQuery(self.query)

