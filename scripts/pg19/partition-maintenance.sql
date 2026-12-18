-- Task 15.3 rolling partition maintenance.
-- Run inside a maintenance window against the production PostgreSQL database:
--   psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f scripts/pg19/partition-maintenance.sql
--
-- Pre-creates current/future monthly partitions and detaches partitions older
-- than the retention window. Detached tables remain in the database for backup
-- verification and must be dropped only after the backup is confirmed.
SELECT jsonb_pretty(jxc_run_partition_maintenance(2, 12));
