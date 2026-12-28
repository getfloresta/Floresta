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

# 1:30, 3 and 6 minutes between attempts: pytest-rerunfailures waits
# `reruns_delay * reruns_delay_backoff_factor ** (n - 1)` before rerun n.
# The 10:30 they add up to is longer than the functional suite usually takes,
# so the attempts hint at the cause: an early one may still share the runner
# with other tests, the last one starts once they are done. Passing early
# speaks against load on the runner; failing until the last one points to it.
# Hints, not proof: a test that fails at random can pass on any attempt.
FLAKY_DEFAULTS = {"reruns": 3, "reruns_delay": 90, "reruns_delay_backoff_factor": 2}


# What a `flaky` marker may carry: our `issue`, and pytest-rerunfailures' own
# keyword arguments (16.7: `get_reruns_count`, `get_reruns_delay`,
# `get_reruns_delay_backoff_factor`, `get_reruns_condition`,
# `_get_rerun_filter_regex`).
FLAKY_KWARGS = {
    "issue",
    "reruns",
    "reruns_delay",
    "reruns_delay_backoff_factor",
    "condition",
    "only_rerun",
    "rerun_except",
}

# pytest-rerunfailures keeps fixtures above function scope alive across
# attempts, so a rerun would start on the nodes and chain of the failed one.
# Session fixtures are left out: here they only check the environment.
SHARED_SCOPES = {"class", "module", "package"}


def shared_fixtures(scopes: dict) -> list:
    """Fixtures, among `scopes` (name to scope), that outlive one attempt."""
    return sorted(name for name, scope in scopes.items() if scope in SHARED_SCOPES)


def flaky_marker_kwargs(nodeid: str, args: tuple, kwargs: dict, scopes: dict) -> dict:
    """
    Check a `flaky` marker and fill its unset arguments with FLAKY_DEFAULTS.
    `scopes` maps every fixture the test uses, directly or not, to its scope.
    Returns the arguments for pytest-rerunfailures, without `issue`.
    Raises ValueError, with the reason, on a bad marker.
    """
    if args:
        raise ValueError(f"{nodeid}: write flaky's arguments as keywords, got {args!r}")

    unknown = sorted(set(kwargs) - FLAKY_KWARGS)
    if unknown:
        raise ValueError(
            f"{nodeid}: flaky got unknown arguments {unknown},"
            f" expected some of {sorted(FLAKY_KWARGS)}"
        )

    rerun_kwargs = dict(kwargs)
    issue = rerun_kwargs.pop("issue", None)
    if isinstance(issue, bool) or not isinstance(issue, int) or issue <= 0:
        raise ValueError(
            f"{nodeid}: flaky needs issue=<number of the issue that tracks it>,"
            f" got issue={issue!r}"
        )

    shared = shared_fixtures(scopes)
    if shared:
        raise ValueError(
            f"{nodeid}: flaky on fixtures that outlive an attempt {shared}:"
            " a rerun would reuse their nodes and chain"
        )

    return {**FLAKY_DEFAULTS, **rerun_kwargs}


def fixture_scopes(item) -> dict:
    """Every fixture `item` uses, directly or through other fixtures, to its scope."""
    # pylint: disable=protected-access
    return {
        name: defs[-1].scope
        for name, defs in item._fixtureinfo.name2fixturedefs.items()
    }


def pytest_collection_modifyitems(config, items):
    """
    Replace each `flaky` marker with a checked one that carries every
    argument. pytest-rerunfailures reads the closest marker, the one added
    first, and lets it win over the command line: `--reruns-delay` is copied
    into it so a local run can still change the wait. pytest-rerunfailures
    refuses reruns under `--pdb`, so there a flaky test runs once.

    A bad marker is a collection error of its test: an xdist worker that
    raises here crashes, and the message is lost.
    """
    debugging = config.option.usepdb
    delay = config.getoption("reruns_delay")
    for item in list(items):
        marker = item.get_closest_marker("flaky")
        if marker is None:
            continue

        try:
            kwargs = flaky_marker_kwargs(
                item.nodeid, marker.args, marker.kwargs, fixture_scopes(item)
            )
        except ValueError as error:
            items.remove(item)
            config.hook.pytest_collectreport(
                report=pytest.CollectReport(item.nodeid, "failed", str(error), [])
            )
            continue

        if delay is not None:
            kwargs["reruns_delay"] = delay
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
