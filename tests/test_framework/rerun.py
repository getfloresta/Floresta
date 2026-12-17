# SPDX-License-Identifier: MIT OR Apache-2.0

"""
tests/test_framework/rerun.py

Pytest plugin that decides which functional tests are rerun, and makes a
rerun start clean (#1438).

A test is rerun only when it says why: `@pytest.mark.flaky(issue=N)`, N being
the issue that tracks its flakiness. Reruns wait with exponential backoff and
the summary lists every one of them (`-r aR` in pyproject.toml).

Datadirs and logs are named after the test (see `create_data_dir_for_daemon`
and `create_logger_for_daemon`), and only tests/run.sh wipes them. Without this
plugin a rerun would start on the chain the failed attempt left behind and
overwrite its logs.

tests/conftest.py loads it with `pytest_plugins`; any other session can load
it with `-p test_framework.rerun`.
"""

import os
import shutil

import pytest
from test_framework.util import Utility

# 2 s, 4 s, 8 s between attempts: pytest-rerunfailures waits
# `reruns_delay * reruns_delay_backoff_factor ** (n - 1)` before rerun n.
FLAKY_DEFAULTS = {"reruns": 3, "reruns_delay": 2, "reruns_delay_backoff_factor": 2}


def shared_node_fixtures(fixturenames) -> list:
    """
    Class-scoped node fixtures a test uses. pytest-rerunfailures keeps
    fixtures above function scope alive across attempts, so a rerun of such a
    test would start on the nodes and chain of the failed attempt.
    """
    return [name for name in fixturenames if name.startswith("shared_")]


def flaky_marker_kwargs(nodeid: str, args: tuple, kwargs: dict, fixturenames) -> dict:
    """
    Check a `flaky` marker and fill its unset arguments with FLAKY_DEFAULTS.
    """
    if args:
        raise pytest.UsageError(
            f"{nodeid}: write flaky's arguments as keywords, got {args!r}"
        )

    issue = kwargs.get("issue")
    if isinstance(issue, bool) or not isinstance(issue, int) or issue <= 0:
        raise pytest.UsageError(
            f"{nodeid}: flaky needs issue=<number of the issue that tracks it>,"
            f" got issue={issue!r}"
        )

    shared = shared_node_fixtures(fixturenames)
    if shared:
        raise pytest.UsageError(
            f"{nodeid}: flaky on class-scoped nodes {shared}: a rerun would"
            " reuse their chain"
        )

    return {**FLAKY_DEFAULTS, **kwargs}


def pytest_collection_modifyitems(config, items):
    """
    Replace each `flaky` marker with a checked one that carries every
    argument. pytest-rerunfailures reads the closest marker, the one added
    first. It refuses reruns under `--pdb`, so there a flaky test runs once.
    """
    debugging = config.option.usepdb
    for item in items:
        marker = item.get_closest_marker("flaky")
        if marker is None:
            continue

        kwargs = flaky_marker_kwargs(
            item.nodeid, marker.args, marker.kwargs, item.fixturenames
        )
        if debugging:
            kwargs["reruns"] = 0
        item.add_marker(pytest.mark.flaky(**kwargs), append=False)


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

    shutil.rmtree(os.path.join(data_root, test_name), ignore_errors=True)


@pytest.fixture(autouse=True)
def clean_rerun_attempt(request):
    """
    Give every rerun attempt fresh folders. Autouse, so it runs before the
    logging and node fixtures of the same scope open anything.
    """
    attempt = getattr(request.node, "execution_count", 1)
    if attempt <= 1:
        return

    start_attempt(
        request.node.name,
        attempt,
        logs_root=Utility.get_log_path(),
        data_root=os.path.join(Utility.get_integration_test_dir(), "data"),
    )
