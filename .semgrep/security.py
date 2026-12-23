# Fixtures for the security rules in security.yml (make lint-semgrep-test).
import asyncio
import shlex


async def run(command):
    # ruleid: no-create-subprocess-shell-in-tools
    await asyncio.create_subprocess_shell(command)
    # ok: no-create-subprocess-shell-in-tools
    await asyncio.create_subprocess_exec(*shlex.split(command))
