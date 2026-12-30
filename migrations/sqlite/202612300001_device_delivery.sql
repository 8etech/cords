-- SQLx reader fence. Older clients must not drop issued device records,
-- reserved KeyPackages or delivery state on the next sealed vault write.
SELECT 1;
