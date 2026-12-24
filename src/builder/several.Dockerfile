# What all images have in common. It is built and stored only once.
FROM alpine:3 AS base
RUN apk add --no-cache ca-certificates tzdata && adduser -D app
WORKDIR /app
USER app

# The first image: docker build --target web
FROM base AS web
EXPOSE 8080
CMD ["sh", "-c", "echo web is running && exec sleep infinity"]

# The second one: docker build --target worker
FROM base AS worker
CMD ["sh", "-c", "echo worker is running && exec sleep infinity"]
