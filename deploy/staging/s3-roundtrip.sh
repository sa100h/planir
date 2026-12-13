#!/usr/bin/env bash
# Живой S3 round-trip: put → get → delete объекта под префиксом selftest/<uuid>.
# Креды только из env (S3_ENDPOINT_URL / S3_BUCKET / S3_REGION / AWS_ACCESS_KEY_ID / AWS_SECRET_ACCESS_KEY).
# НЕ печатает ключи. НЕ трогает ключи вне selftest/<uuid>.
set -euo pipefail

: "${S3_ENDPOINT_URL:?set S3_ENDPOINT_URL}"
: "${S3_BUCKET:?set S3_BUCKET}"
: "${AWS_ACCESS_KEY_ID:?set AWS_ACCESS_KEY_ID}"
: "${AWS_SECRET_ACCESS_KEY:?set AWS_SECRET_ACCESS_KEY}"

RUN_UUID="$(cat /proc/sys/kernel/random/uuid 2>/dev/null || python3 -c 'import uuid; print(uuid.uuid4())')"
KEY="selftest/${RUN_UUID}/roundtrip.bin"
CONTENT_TYPE="application/octet-stream"

# временные байты: deterministic content (не секрет)
TMP_FILE="$(mktemp /tmp/s3-roundtrip.XXXXXX)"
python3 -c "import hashlib; d=b'planir-s3-roundtrip-${RUN_UUID}'*64; open('$TMP_FILE','wb').write(d)"

cleanup() { rm -f "$TMP_FILE"; }
trap cleanup EXIT

echo "S3_ENDPOINT_URL=${S3_ENDPOINT_URL}"
echo "S3_BUCKET=${S3_BUCKET}"
echo "KEY=${KEY}"

uv run --quiet --with boto3 python - "$KEY" "$CONTENT_TYPE" "$TMP_FILE" <<'PY'
import sys, os, hashlib, time
import boto3
import botocore
from botocore.exceptions import ClientError

key, content_type, tmp_file = sys.argv[1], sys.argv[2], sys.argv[3]
endpoint = os.environ["S3_ENDPOINT_URL"]
bucket = os.environ["S3_BUCKET"]
region = os.environ.get("S3_REGION") or None
region = region or "us-east-1"

sess = boto3.session.Session(
    aws_access_key_id=os.environ["AWS_ACCESS_KEY_ID"],
    aws_secret_access_key=os.environ["AWS_SECRET_ACCESS_KEY"],
    region_name=region,
)
s3 = sess.client("s3", endpoint_url=endpoint)

with open(tmp_file, "rb") as f:
    payload = f.read()
size = len(payload)
sha = hashlib.sha256(payload).hexdigest()

t0 = time.time()
s3.put_object(Bucket=bucket, Key=key, Body=payload, ContentType=content_type)
t_put = time.time() - t0

t0 = time.time()
obj = s3.get_object(Bucket=bucket, Key=key)
got = obj["Body"].read()
t_get = time.time() - t0

ct = obj.get("ContentType")
size_ok = len(got) == size
hash_ok = hashlib.sha256(got).hexdigest() == sha

# анонимный GET: отдельный клиент без credentials (убираем env-креды до создания)
saved_env = {v: os.environ.pop(v, None) for v in ("AWS_ACCESS_KEY_ID","AWS_SECRET_ACCESS_KEY","AWS_SESSION_TOKEN","AWS_PROFILE")}
try:
    anon = boto3.session.Session().client("s3", endpoint_url=endpoint, region_name=region,
                                          config=boto3.session.Config(signature_version=botocore.UNSIGNED))
finally:
    for v, val in saved_env.items():
        if val is not None:
            os.environ[v] = val
t0 = time.time()
anon_status = None
try:
    anon.get_object(Bucket=bucket, Key=key)
    anon_status = 200
except Exception as e:
    anon_status = getattr(e, "response", {}).get("ResponseMetadata", {}).get("HTTPStatusCode") if hasattr(e, "response") else str(e)[:60]
t_anon = time.time() - t0

s3.delete_object(Bucket=bucket, Key=key)
t0 = time.time()
listed = s3.list_objects_v2(Bucket=bucket, Prefix="selftest/")
count = listed.get("KeyCount", 0)
t_cleanup = time.time() - t0

print(f"put_sec={t_put:.3f}")
print(f"get_sec={t_get:.3f}")
print(f"anon_get_sec={t_anon:.3f}")
print(f"cleanup_sec={t_cleanup:.3f}")
print(f"size_in={size}")
print(f"size_out={len(got)}")
print(f"sha256={sha}")
print(f"content_type={ct}")
print(f"size_ok={size_ok}")
print(f"hash_ok={hash_ok}")
print(f"anon_get_status={anon_status}")
print(f"selftest_keycount_after_cleanup={count}")

ok = size_ok and hash_ok and ct == content_type
sys.exit(0 if ok else 1)
PY

echo "roundtrip: OK (exit $?)"
