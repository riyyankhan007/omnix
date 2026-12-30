"""Fresh process per variant. Keep all original observations."""
import csv
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess

variants = 'owned borrow small stack clone elide destination temporary region separate grow reserve churn'
exe = Path('bench.exe' if os.name == 'nt' else 'bench').resolve()
print(platform.platform(), platform.machine(), os.getenv('PROCESSOR_IDENTIFIER',''))
print(subprocess.check_output(['rustc','-V'], text=True).strip())
print('variant median_us p99_us median_clear_us calls explicit_bytes stored_size peak_bytes')
with open('samples.csv', 'w', newline='') as raw:
    writer = csv.writer(raw, lineterminator='\n')
    writer.writerow('variant batch ns clear_ns calls explicit_bytes stored_size peak_bytes checksum'.split())
    for name in variants.split():
        rows = []
        expected = 1000*sum(b'ownership')
        if name in ('region','separate'):
            expected *= 8
        if name in ('grow','reserve'):
            expected = sum(2*i+15 for i in range(1000))
        if name == 'churn':
            expected = 4000028000000
        for _ in range(5 if name=='churn' else 1):
            lines = subprocess.check_output([exe,name], text=True, timeout=30).splitlines()
            if len(lines) != (1 if name=='churn' else 100):
                raise ValueError(name)
            for line in lines:
                row = [int(n) if n else None for n in line.split(',')]
                if row[-1] != expected:
                    raise ValueError((name, row))
                writer.writerow([name]+row)
                rows.append(row)
        columns = list(zip(*rows))
        times = sorted(columns[1])
        print(name, statistics.median(times)/1000,
              times[math.ceil(.99*len(times))-1]/1000 if len(times)>=100 else '-',
              statistics.median(columns[2])/1000 if name!='churn' else '-',
              *(statistics.median_low(c) for c in columns[3:6]), max(columns[6]))
