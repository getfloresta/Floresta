# SPDX-License-Identifier: MIT OR Apache-2.0

"""
tests/test_framework/rerun.py

Pytest plugin that makes a rerun of a functional test start clean.

Datadirs and logs are named after the test (see `create_data_dir_for_daemon`
and `create_logger_for_daemon`), and only tests/run.sh wipes them. Without this
plugin a rerun would start on the chain the failed attempt left behind and
overwrite its logs (#1438).

tests/conftest.py loads it with `pytest_plugins`; any other session can load
it with `-p test_framework.rerun`.
"""

import os
import shutil

import pytest
from test_framework.util import Utility


def free_attempt_folder(folder: str) -> str:
    """
    `folder`, or `folder.1`, `folder.2`, ... when an earlier session on the
    same commit left it behind (`run.sh --preserve-data-dir` keeps logs).
    """
    candidate, suffix = folder, 0
    while os.path.exists(candidate):
        suffix += 1
        candidate = f"{folder}.{suffix}"

    return candidate


def start_attempt(test_name: str, attempt: int, logs_root: str, data_root: str):
    """
    Prepare the folders of `test_name` for its attempt number `attempt`.

    From the second attempt on, the previous attempt's logs move to
    `<test_name>.attempt-<attempt - 1>` (see `free_attempt_folder`) and its
    datadir is deleted.
    """
    if attempt <= 1:
        return

    logs = os.path.join(logs_root, test_name)
    if os.path.exists(logs):
        os.rename(logs, free_attempt_folder(f"{logs}.attempt-{attempt - 1}"))

    data = os.path.join(data_root, test_name)
    if os.path.exists(data):
        shutil.rmtree(data)


@pytest.fixture(autouse=True)
def clean_rerun_attempt(request):
    """
    Give every rerun attempt fresh folders. Autouse, so it runs before the
    logging and node fixtures of the same scope open anything.

    pytest-rerunfailures reruns the same item, so the `rep_<phase>` reports
    that conftest.py keeps on it go too: until this attempt's own phases
    replace them, its fixtures and test would see the failed attempt's.
    They are marked "rerun", not failed, except with a `condition` that only
    a later phase matched; then `setup_logging` would log the old traceback
    again when this attempt fails before its call.
    """
    attempt = getattr(request.node, "execution_count", 1)
    if attempt <= 1:
        return

    for phase in ("setup", "call", "teardown"):
        if hasattr(request.node, f"rep_{phase}"):
            delattr(request.node, f"rep_{phase}")

    start_attempt(
        request.node.name,
        attempt,
        logs_root=Utility.get_log_path(),
        data_root=os.path.join(Utility.get_integration_test_dir(), "data"),
    )
