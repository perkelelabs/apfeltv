"""Serve pyatv's fake Companion Apple TV on 127.0.0.1:49999 (code 1111)."""
import asyncio, sys

sys.path.insert(0, "/pyatv")
from tests.fake_device.companion import FakeCompanionService, FakeCompanionState


async def main():
    state = FakeCompanionState()
    server = await asyncio.get_running_loop().create_server(
        lambda: FakeCompanionService(state), "127.0.0.1", 49999)
    print("ready", flush=True)
    await server.serve_forever()


asyncio.run(main())
