FROM node:20-bookworm-slim

RUN apt-get update \
  && apt-get install -y --no-install-recommends python3 python3-venv python3-pip ffmpeg ca-certificates \
  && rm -rf /var/lib/apt/lists/*

RUN python3 -m venv /opt/venv
ENV PATH=/opt/venv/bin:$PATH VIRTUAL_ENV=/opt/venv

WORKDIR /app
COPY requirements.txt .
# Önce CPU torch (büyük CUDA tekerleği yerine), sonra kalan bağımlılıklar.
# Not: Resemble bu imajda CPU'da çalışır (GPU için nvidia runtime'lı ayrı imaj gerekir).
RUN pip install --no-cache-dir --upgrade pip \
  && pip install --no-cache-dir torch torchaudio --index-url https://download.pytorch.org/whl/cpu \
  && pip install --no-cache-dir -r requirements.txt

COPY . .
RUN chmod +x bin/deep-filter-linux-* || true

ENV FFMPEG=ffmpeg PYTHON=python3
EXPOSE 8787
CMD ["node", "server.mjs"]
