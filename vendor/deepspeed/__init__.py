# Minimal local stub so resemble-enhance inference imports succeed on CPU Windows.
# DeepSpeed is only used by resemble-enhance training code, never by inference.
class DeepSpeedConfig:
    def __init__(self, config=None, **kwargs):
        self.config = config


def init_distributed(*args, **kwargs):
    raise RuntimeError("DeepSpeed stub: distributed training not available")
