"""Assert the complete two-contact wire format from the native synthetic fixture."""
from pathlib import Path
import json,struct,subprocess as sp
payload=sp.check_output([str(Path('target/native/extra-input-test.exe').resolve())])
assert len(payload)==24*5
packets=[payload[i:i+24] for i in range(0,len(payload),24)]
for seq,p in enumerate(packets,1):
    assert struct.unpack('!I',p[:4])[0]==seq and p[4]==15
assert [x[5] for x in packets]==[3,2,0,0,0]
assert struct.unpack('!HHHH',packets[0][6:14])==(16383,32767,49151,32767)
assert struct.unpack('!HH',packets[0][18:22])==(512,1024)
assert [p[14] for p in packets]==[1,1,0,0,0]
assert [p[17] for p in packets]==[0,0,1,1,1]
report=dict(input='simulated',gyro_motion=True,contacts=2,independent_release=True,focus_loss_snapshots=3,system_input_injected=False)
Path('evidencias/m4/contacts.json').write_text(json.dumps(report,indent=2))
print(report)
