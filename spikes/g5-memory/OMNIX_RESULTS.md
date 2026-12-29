# G5 spike: actual Omnix compiler benchmarks vs prototype tiers

Linux-7.0.0-58-generic-x86_64-with-glibc2.39; compiler `omnix-rs 0.4.0 (G4)` sha256:9dd1f7d4cceb3e5e (prebuilt target/release binary, not rebuilt by this script); tiers.c `cc -O2`. Median of 5 fresh processes; peak RSS = VmHWM polled from /proc (ru_maxrss has an ~11 MiB floor in this sandbox). Checksums asserted identical across all cells of a workload.

Reading: `omnix-g4 (actual)` is the real G4 compiler+runtime (conservative GC, aliasing). `tier:*` rows are hand-written C upper bounds for a future compiler that could prove the tier (see tiers.c honesty notes: one block vs Omnix container+impl, no bounds checks, exact GC roots favour the gc tier). The gap is therefore *headroom if analysis succeeds*, not a promised speedup. `share` is the counter-case where aliasing wins: within tiers, pointer-copy (gc) vs rc/arc/clone is the memory signal; the omnix-g4 share row also carries native loop/call overhead, so its ratio to tier:gc is not a memory effect. *n/a RSS: cell too short to poll VmHWM reliably.

| workload | strategy | median ms | peak RSS MiB | vs omnix-g4 |
|---|---|---:|---:|---:|
| churn_list | omnix-g4 (actual) | 399.51 | 65.8 | 1.00x |
| churn_list | tier:stack | 4.42 | 1.2 | 90.39x |
| churn_list | tier:region | 11.01 | 1.3 | 36.29x |
| churn_list | tier:owned | 26.06 | 1.3 | 15.33x |
| churn_list | tier:rc | 60.07 | 1.2 | 6.65x |
| churn_list | tier:gc | 202.13 | 38.9 | 1.98x |
| request | omnix-g4 (actual) | 117.41 | 36.3 | 1.00x |
| request | tier:stack | 6.14 | 1.3 | 19.12x |
| request | tier:region | 5.71 | 1.3 | 20.56x |
| request | tier:owned | 6.56 | 1.2 | 17.90x |
| request | tier:rc | 6.46 | 1.3 | 18.17x |
| request | tier:gc | 56.29 | 32.6 | 2.09x |
| share | omnix-g4 (actual) | 63.76 | 1.6 | 1.00x |
| share | tier:gc | 2.0 | n/a* | 31.88x |
| share | tier:rc | 23.49 | 1.3 | 2.71x |
| share | tier:arc | 171.07 | 1.3 | 0.37x |
| share | tier:clone | 91.7 | 1.2 | 0.70x |
| live_churn | omnix-g4 (actual) | 247.84 | 69.4 | 1.00x |
| live_churn | tier:hybrid | 5.27 | 2.8 | 47.03x |
| live_churn | tier:region | 7.05 | 2.8 | 35.15x |
| live_churn | tier:owned | 26.94 | 2.8 | 9.20x |
| live_churn | tier:rc | 15.84 | 2.8 | 15.65x |
| live_churn | tier:gc | 144.42 | 40.4 | 1.72x |
| string_churn | omnix-g4 (actual) | 292.18 | 91.4 | 1.00x |
| string_churn | tier:stack | 102.7 | 1.5 | 2.84x |
| string_churn | tier:region | 103.1 | 1.5 | 2.83x |
| string_churn | tier:owned | 153.57 | 1.4 | 1.90x |
| string_churn | tier:rc | 123.66 | 1.5 | 2.36x |
| string_churn | tier:gc | 315.78 | 37.1 | 0.93x |
| record_churn | omnix-g4 (actual) | 227.98 | 52.9 | 1.00x |
| record_churn | tier:stack | 2.99 | 1.2 | 76.25x |
| record_churn | tier:region | 17.0 | 1.3 | 13.41x |
| record_churn | tier:owned | 55.53 | 1.3 | 4.11x |
| record_churn | tier:rc | 29.24 | 1.3 | 7.80x |
| record_churn | tier:gc | 256.8 | 38.1 | 0.89x |
| request_map | omnix-g4 (actual) | 695.21 | 69.5 | 1.00x |

## Compiler build cost (omnix-rs build, median of 3)

| program | build ms | native binary bytes |
|---|---:|---:|
| omnix/churn_list.omx | 65.1 | 26952 |
| omnix/request.omx | 70.0 | 27112 |
| omnix/share.omx | 64.1 | 26992 |
| omnix/live_churn.omx | 73.2 | 26952 |
| omnix/string_churn.omx | 69.5 | 27032 |
| omnix/record_churn.omx | 66.0 | 26880 |
| omnix/request_map.omx | 43.0 | 27384 |
