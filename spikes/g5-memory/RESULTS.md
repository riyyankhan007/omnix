# G5 memory spike results

Linux-7.0.0-58-generic-x86_64-with-glibc2.39

hand-specialised C upper bounds; compiler analysis not implemented; current replica scans explicit roots (favours current); median of 5, fresh process each

| workload | strategy | median ms | peak RSS MiB | allocs | collections | leaked B |
|---|---|---:|---:|---:|---:|---:|
| churn | current | 142.29 | 73.6 | 2000000 | 4 | 0 |
| churn | stack | 2.49 | 1.6 | 2000000 | 0 | 0 |
| churn | owned | 28.4 | 1.6 | 2000000 | 0 | 0 |
| churn | region | 12.08 | 1.7 | 2000000 | 0 | 0 |
| churn | rc | 34.9 | 1.6 | 2000000 | 0 | 0 |
| tree | current | 287.0 | 73.6 | 4000000 | 8 | 0 |
| tree | owned | 213.78 | 16.9 | 4000000 | 0 | 0 |
| tree | region | 49.89 | 13.8 | 4000000 | 0 | 0 |
| request | current | 200.25 | 73.7 | 4000000 | 8 | 0 |
| request | region | 15.18 | 1.6 | 4000000 | 0 | 0 |
| request | owned | 72.94 | 1.7 | 4000000 | 0 | 0 |
| request | rc | 79.76 | 1.6 | 4000000 | 0 | 0 |
| share | current | 2.72 | 1.6 | 1 | 0 | 0 |
| share | rc | 24.33 | 1.6 | 1 | 0 | 0 |
| share | arc | 108.17 | 1.6 | 1 | 0 | 0 |
| share | clone | 57.92 | 1.6 | 5000000 | 0 | 0 |
| cycle | current | 13.13 | 6.9 | 400000 | 10 | 0 |
| cycle | rc | 28.68 | 38.2 | 400000 | 0 | 32000000 |
| cycle | selgc | 14.9 | 5.3 | 400000 | 10 | 0 |
| cycle | region | 3.0 | 4.0 | 400000 | 0 | 0 |
| live | current | 326.25 | 98.1 | 2200000 | 4 | 0 |
| live | hybrid | 17.18 | 18.4 | 200000 | 0 | 0 |
| live | region | 11.41 | 15.3 | 200000 | 0 | 0 |
