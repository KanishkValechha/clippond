import time


def until(what, limit, check):
    """Waits until `check` gives something, and returns that. Says how long it took."""
    started = time.monotonic()
    while True:
        found = check()
        took = time.monotonic() - started
        if found:
            print(f"    {what}: {took:.1f} s", flush=True)
            return found
        if took > limit:
            raise AssertionError(f"not within {limit} s: {what}")
        time.sleep(0.1)
