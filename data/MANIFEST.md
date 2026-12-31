# Hourly grid extracts

Byte-for-byte copies of the public empirical inputs supplied in `/tmp/sota-data/`. The source names, SHA-256 digests and observation vintage below identify the exact snapshot. No upstream release identifier, retrieval URL, revision date or imputation log accompanied these extracts. The clock is the file's LST label, with 24 hours per day.

| Source basename | First through last observation (LST) | Data rows | Columns | SHA-256 |
|---|---|---:|---:|---|
| ercot_hourly_2025.csv | 2025-01-01 00:00 through 2025-12-31 23:00 | 8760 | 6 | 7ff15391e0ea0ff50f24298d3a98f6972095cd49f5e2ae492b4737e8905de84b |
| pjm_hourly_2025.csv | 2025-01-01 00:00 through 2025-12-31 23:00 | 8760 | 6 | 3371983e72c79b7cb89eba35afe283fd5b2a920195d5895cc5626bee0bb9aa17 |

Columns are zero-based hour_idx, lst_timestamp, demand_mw, wind_mw, solar_mw and vre_mw (wind plus solar). No blank cells. Some ERCOT values on December 5 follow linear increments and may already be interpolated. No local corrections were applied. Neither file measures prices, battery operation, temperature or AGC.
