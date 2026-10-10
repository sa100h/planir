import socket
import time

host, port = "127.0.0.1", 6379
t0 = time.time()
try:
    s = socket.create_connection((host, port), timeout=2)
    s.sendall(b"PING\r\n")
    r = s.recv(64)
    s.close()
    print(f"{host}:{port} PING -> {r!r} (rtt {1000*(time.time()-t0):.1f} ms)")
except Exception as e:
    print(f"{host}:{port} ERROR: {e}")
