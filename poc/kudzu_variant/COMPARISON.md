# Control comparisons

Each row uses 16 blocks with fixed proposer 0. Values in virtual ms are means at the proposer unless marked otherwise. R2 is one committee in two regions. PC and NC have different conditions. See the [report](REPORT.md) for interpretation.

## 10 ms releases

Each cell gives **offer gap / conditional confirmation / regional decision / arrival to regional decision**. The two confirmation latencies start at issue. Arrival starts at the scheduled input time and includes queueing. OS-1 uses its conditional NC. OK-1 uses PC and the earliest covering regional decision.

| Layout, mode, size | OS-1 W2 | OK-1 W1 | OK-1 W2 | OK-1 W4 |
|---|---:|---:|---:|---:|
| R1 full 4 KiB | 10.00 / 4.09 / 6.37 / 6.37 | 10.00 / 4.03 / 6.32 / 6.32 | 10.00 / 4.03 / 6.32 / 6.32 | 10.00 / 4.03 / 6.32 / 6.32 |
| R1 coded 4 KiB | 10.00 / 4.09 / 8.32 / 8.32 | 10.00 / 4.03 / 8.27 / 8.27 | 10.00 / 4.03 / 8.27 / 8.27 | 10.00 / 4.03 / 8.27 / 8.27 |
| R1 full 128 KiB | 10.00 / 4.09 / 14.51 / 14.51 | 14.46 / 4.04 / 14.46 / 47.92 | 10.00 / 4.03 / 14.46 / 14.46 | 10.00 / 4.03 / 14.46 / 14.46 |
| R1 coded 128 KiB | 10.00 / 4.09 / 13.80 / 13.80 | 13.76 / 4.04 / 13.76 / 41.96 | 10.00 / 4.03 / 13.75 / 13.75 | 10.00 / 4.03 / 13.75 / 13.75 |
| R2 full 4 KiB | 15.10 / 15.10 / 17.38 / 55.56 | 17.33 / 15.04 / 17.33 / 72.31 | 10.00 / 15.03 / 17.32 / 17.32 | 10.00 / 15.03 / 17.32 / 17.32 |
| R2 coded 4 KiB | 15.09 / 15.09 / 19.28 / 57.39 | 19.24 / 15.04 / 19.24 / 88.52 | 10.00 / 15.03 / 19.23 / 19.23 | 10.00 / 15.03 / 19.23 / 19.23 |
| R2 full 128 KiB | 15.10 / 15.10 / 25.51 / 63.69 | 25.46 / 15.04 / 25.46 / 141.39 | 12.55 / 15.04 / 25.46 / 44.57 | 10.00 / 15.03 / 25.46 / 25.46 |
| R2 coded 128 KiB | 15.09 / 15.09 / 23.75 / 61.86 | 23.71 / 15.04 / 23.71 / 126.51 | 11.73 / 15.04 / 23.71 / 36.70 | 10.00 / 15.03 / 23.70 / 23.70 |

## Saturated input

Native and OK-1 cells give **offer gap / issue to regional decision / issue to decision at all 15 observers**. The next column gives mean and p95 leader gaps between consecutive OK-1 decisions. Last column is the absolute last decision time measured from first offer, including the initial pipeline fill. The native stop event censors trailing slow evidence. Only first decisions are compared.

| Layout, mode, size | Native Kudzu | OK-1 W4 | OK-1 decision gaps | Last of 16, native / OK-1 |
|---|---:|---:|---:|---:|
| R1 full 4 KiB | 4.62 / 4.62 / 4.62 | 1.33 / 6.47 / 6.47 | 1.33 / 5.48 | 73.94 / 26.36 |
| R1 coded 4 KiB | 4.30 / 4.30 / 4.30 | 1.69 / 8.34 / 8.34 | 1.69 / 7.78 | 68.73 / 33.62 |
| R1 full 128 KiB | 18.84 / 18.84 / 18.84 | 7.17 / 32.16 / 32.16 | 8.45 / 8.46 | 301.48 / 141.31 |
| R1 coded 128 KiB | 9.04 / 9.04 / 9.04 | 3.66 / 16.96 / 16.96 | 3.67 / 9.22 | 144.58 / 70.97 |
| R2 full 4 KiB | 15.62 / 15.62 / 15.62 | 3.53 / 17.47 / 22.07 | 3.53 / 16.48 | 249.94 / 70.36 |
| R2 coded 4 KiB | 15.30 / 15.30 / 15.30 | 3.88 / 19.31 / 22.30 | 3.88 / 18.75 | 244.73 / 77.48 |
| R2 full 128 KiB | 29.84 / 29.84 / 29.84 | 7.90 / 34.91 / 34.91 | 8.45 / 8.47 | 477.48 / 152.31 |
| R2 coded 128 KiB | 20.04 / 20.04 / 20.04 | 5.43 / 25.16 / 28.27 | 5.46 / 13.99 | 320.58 / 105.55 |

## OK-1 resources at 10 ms pacing, W4

Application frame KiB per offer. All senders includes A. A's sent bytes include both control and body traffic. Controls exclude body, assigned shard and echo frames.

| Layout, mode, size | A | All senders | Controls | Leader PC | All observers decided |
|---|---:|---:|---:|---:|---:|
| R1 full 4 KiB | 40.7 | 110.7 | 78.4 | 4.03 ms | 6.32 ms |
| R1 coded 4 KiB | 23.2 | 225.0 | 96.7 | 4.03 ms | 8.27 ms |
| R1 full 128 KiB | 1032.7 | 1102.7 | 78.4 | 4.03 ms | 14.46 ms |
| R1 coded 128 KiB | 370.4 | 3498.8 | 96.7 | 4.03 ms | 13.75 ms |
| R2 full 4 KiB | 40.7 | 110.7 | 78.4 | 15.03 ms | 22.05 ms |
| R2 coded 4 KiB | 23.2 | 225.0 | 96.7 | 15.03 ms | 22.22 ms |
| R2 full 128 KiB | 1032.7 | 1102.7 | 78.4 | 15.03 ms | 25.46 ms |
| R2 coded 128 KiB | 370.4 | 3498.9 | 96.7 | 15.03 ms | 26.69 ms |

## Sensitivity and long leases

Mid uses W3. Half reduces each NIC to 500 Mbit/s. Exec sets serial execution to 12 ms. Long runs use 500 offers. Other inputs are unchanged from the 10 ms cases. Times in ms.

| Case | Offer gap | Decision gap mean / p95 | Issue to PC / decision | Input to decision | Missing |
|---|---:|---:|---:|---:|---:|
| mid-r2-full-131072-w3 | 10.00 | 10.00 / 10.01 | 15.03 / 25.46 | 25.46 | 0 |
| half-r2-full-131072-w2 | 16.96 | 16.96 / 17.11 | 15.08 / 34.37 | 86.17 | 0 |
| half-r2-full-131072-w4 | 14.67 | 16.91 / 16.92 | 32.51 / 61.44 | 85.78 | 0 |
| exec-r2-full-4096-w4 | 12.00 | 12.00 / 12.00 | 15.03 / 17.32 | 32.32 | 0 |
| mid-r2-coded-131072-w3 | 10.00 | 10.00 / 10.01 | 15.03 / 23.70 | 23.70 | 0 |
| half-r2-coded-131072-w2 | 13.93 | 13.93 / 18.42 | 15.08 / 28.42 | 57.90 | 0 |
| half-r2-coded-131072-w4 | 10.00 | 10.00 / 10.01 | 15.07 / 28.42 | 28.42 | 0 |
| exec-r2-coded-4096-w4 | 12.00 | 12.00 / 12.00 | 15.03 / 19.23 | 34.23 | 0 |
| long-r2-full-4096-w4 | 10.00 | 10.00 / 10.00 | 15.03 / 17.32 | 17.32 | 0 |
| long-r2-coded-4096-w4 | 10.00 | 10.00 / 10.00 | 15.03 / 19.23 | 19.23 | 0 |

Inputs include [native Kudzu](native/results/summary.csv), [OS-1](../simplex_variant/results/measurements.csv), [OK-1](results/summary.csv), [probes](results/probes/summary.csv) and [long leases](results/long/summary.csv).

Matched OS-1 case IDs are 989bf8dc9aaf1c7e, d004309aff3abe4b, fe8472bc8213cd83, 8552d3bee705fbac, 4c717eae029d6f3f, 1522253be4b9bd3f, 1411423aedca30de, 710fc2f5c3a61e5b.
